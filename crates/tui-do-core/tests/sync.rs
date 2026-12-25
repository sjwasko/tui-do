//! The sync engine against a mock Vikunja.
//!
//! These are the tests that cover rule 5 end to end: a local change lands in the store
//! immediately, reaches the server afterwards, and either settles or is rolled back.
//! The mock exists because the interesting cases -- a 403 on the first of two queued
//! edits, a pull arriving between a write and its push -- are ones a live server cannot
//! be asked for on demand.

// A test reports failure by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::panic
)]

use std::sync::Arc;

use serde_json::json;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tui_do_api::models::{Label, LabelId, Project, ProjectId, Task, TaskComment, TaskId};
use tui_do_api::{Client, Credentials};
use tui_do_core::store::{LabelFilter, LabelSort, Mutation, Store, Subject, LAST_PULL};
use tui_do_core::sync::{Backoff, Reach, Sync, SyncEvent};
use wiremock::matchers::{body_partial_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API: &str = "/api/v1";

/// A task as the server sends it, zero-time dates and null collections included.
fn task_json(id: i64, title: &str) -> serde_json::Value {
    json!({
        "id": id,
        "project_id": 1,
        "title": title,
        "description": "",
        "done": false,
        "done_at": "0001-01-01T00:00:00Z",
        "due_date": "0001-01-01T00:00:00Z",
        "labels": null,
        "assignees": null,
        "created": "2026-08-01T10:00:00Z",
        "updated": "2026-08-01T10:00:00Z"
    })
}

fn task(id: i64, title: &str) -> Task {
    Task {
        id: TaskId(id),
        project_id: ProjectId(1),
        title: title.to_string(),
        ..Task::default()
    }
}

fn label(id: i64, title: &str) -> Label {
    Label {
        id: LabelId(id),
        title: title.to_string(),
        ..Label::default()
    }
}

/// Mount everything a pull touches, with `tasks` as the (single) page of tasks.
async fn mount_pull(server: &MockServer, tasks: Vec<serde_json::Value>) {
    Mock::given(method("GET"))
        .and(path(format!("{API}/info")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "v2.5.0",
            "max_items_per_page": 50
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/user")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": 1, "username": "swasko"})),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/projects")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([
                    {"id": 1, "title": "Work", "views": null},
                    {"id": -1, "title": "Favorites", "views": null}
                ]))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{"id": 7, "title": "errands"}]))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::Value::Array(tasks))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(server)
        .await;
}

/// Mount `GET /tasks/{id}` — the read a push now does before it writes.
///
/// A push replays the local edit onto the server's current copy rather than sending a
/// task read minutes ago, so every test that pushes an `UpdateTask` needs the server to
/// have one. `title` is what the server holds: pass what the edit was based on and the
/// merge is a no-op, pass something else to make it a concurrent change.
async fn mount_task_read(server: &MockServer, id: i64, title: &str) {
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(id, title)))
        .mount(server)
        .await;
}

fn engine(server: &MockServer, store: &Store) -> (Sync, UnboundedReceiver<SyncEvent>) {
    let client = Client::builder(server.uri())
        .credentials(Credentials::api_token("tk_test"))
        .build()
        .expect("client");
    let (tx, rx) = unbounded_channel();
    (Sync::new(client, store.clone()).with_events(tx), rx)
}

fn events(rx: &mut UnboundedReceiver<SyncEvent>) -> Vec<SyncEvent> {
    let mut all = Vec::new();
    while let Ok(event) = rx.try_recv() {
        all.push(event);
    }
    all
}

#[tokio::test]
async fn a_pull_fills_the_store_and_records_what_it_learned() {
    let server = MockServer::start().await;
    mount_pull(
        &server,
        vec![
            task_json(1, "write the sync engine"),
            task_json(2, "test it"),
        ],
    )
    .await;
    let store = Store::in_memory().unwrap();
    let (sync, mut rx) = engine(&server, &store);

    let report = sync.pull().await.unwrap();

    assert_eq!(report.tasks, 2);
    assert_eq!(report.labels, 1);
    assert_eq!(report.projects, 2, "the pseudo-project is stored too");
    assert_eq!(store.task_counts().await.unwrap(), (2, 2));
    // Stored so an offline start knows the page size rather than guessing one.
    assert_eq!(store.page_cap().await.unwrap(), Some(50));
    assert!(store.last_pull().await.unwrap().is_some());
    // The sidebar gets Favorites; a write-target picker does not.
    assert_eq!(store.project_counts().await.unwrap(), (1, 1));

    let seen = events(&mut rx);
    assert!(matches!(seen.first(), Some(SyncEvent::Started(_))));
    assert!(seen.iter().any(|e| matches!(e, SyncEvent::Progress { .. })));
}

#[tokio::test]
async fn an_archived_project_and_its_tasks_survive_a_pull() {
    // `GET /projects` omits archived projects unless asked for them, and `retain_projects`
    // deletes every project the listing did not name *and cascades to its tasks*. So the
    // one missing query parameter is a data-loss bug, and it runs on every pull -- both
    // reaches call `pull_lists` unconditionally, so `Reach` does not contain it.
    //
    // The mock answers the two shapes differently, exactly as the server does: ask
    // without the parameter and the archived project is simply not there. That is what
    // makes this a regression test rather than a restatement of the client's behaviour.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/projects")))
        .and(query_param("is_archived", "true"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([
                    {"id": 1, "title": "Work", "views": null},
                    {"id": 2, "title": "Last year", "is_archived": true, "views": null}
                ]))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/projects")))
        .and(query_param_is_missing("is_archived"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{"id": 1, "title": "Work", "views": null}]))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(&server)
        .await;
    for (path_suffix, body) in [
        (
            "info",
            json!({"version": "v2.5.0", "max_items_per_page": 50}),
        ),
        ("user", json!({"id": 1, "username": "swasko"})),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("{API}/{path_suffix}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    for (path_suffix, body) in [
        ("labels", json!([])),
        (
            "tasks",
            json!([{
                "id": 9, "project_id": 2, "title": "filed away",
                "done": false, "labels": null, "assignees": null,
                "created": "2026-08-01T10:00:00Z", "updated": "2026-08-01T10:00:00Z"
            }]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("{API}/{path_suffix}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(body)
                    .append_header("x-pagination-total-pages", "1"),
            )
            .mount(&server)
            .await;
    }

    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);
    sync.pull().await.unwrap();

    let projects = store
        .projects(Default::default(), Default::default())
        .await
        .unwrap();
    assert!(
        projects
            .iter()
            .any(|p| p.id == ProjectId(2) && p.is_archived),
        "the archived project was deleted by the pull that was supposed to fetch it"
    );
    assert_eq!(
        store.task_counts().await.unwrap().0,
        1,
        "the archived project's tasks were cascaded away with it"
    );
}

#[tokio::test]
async fn a_task_a_pull_skipped_stays_inside_the_next_pulls_window() {
    // A pull leaves a task alone when a local change for it is still queued. It had been
    // advancing the watermark past it anyway, so the server's version of that task was
    // dropped and never asked for again -- `updated` only moves when someone edits it
    // *again*, and by then the watermark was long past.
    //
    // On one machine that is a stale row. Across a fleet sharing one server it is worse:
    // the stale row is what the next full-body write sends back, so it silently reverts
    // whatever another box changed on that task.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "the server's newer title")]).await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "local")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "local")),
            after: Box::new(task(1, "what the user typed")),
        })
        .await
        .unwrap();
    let (sync, _rx) = engine(&server, &store);

    let report = sync.pull().await.unwrap();
    assert_eq!(
        report.skipped, 1,
        "the queued edit should have been protected"
    );

    // The task's own `updated` is 2026-08-01T10:00:00Z. The watermark must not have moved
    // past it, or the next incremental pull asks a window this task is not in.
    let watermark = store.last_pull().await.unwrap().expect("a watermark");
    let task_updated = "2026-08-01T10:00:00Z".parse::<jiff::Timestamp>().unwrap();
    assert!(
        watermark <= task_updated,
        "the watermark moved to {watermark}, past the {task_updated} of a task the pull \
         skipped -- no incremental pull will ever ask for it again"
    );
}

#[tokio::test]
async fn a_pull_does_not_overwrite_an_edit_that_has_not_been_sent() {
    // The window this closes: the user edits, a scheduled pull fires before the push,
    // and the server's older copy lands on top of what they are looking at.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "the server's older title")]).await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "what the user typed")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.pull().await.unwrap();

    assert_eq!(report.skipped, 1);
    assert_eq!(report.tasks, 0);
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().title,
        "what the user typed"
    );
}

#[tokio::test]
async fn a_pull_does_not_delete_a_task_created_offline() {
    // Its id is provisional, so it cannot possibly be in the server's list. Retaining
    // naively would delete the task the moment the connection came back.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "a task the server has")]).await;
    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "typed on a train")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.pull().await.unwrap();

    assert!(
        store.task(provisional).await.unwrap().is_some(),
        "the offline task was deleted by the first pull"
    );
    assert_eq!(store.pending_count().await.unwrap(), 1);
}

#[tokio::test]
async fn a_pull_removes_what_the_server_no_longer_has() {
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "still there")]).await;
    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![task(1, "still there"), task(2, "deleted elsewhere")])
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.pull().await.unwrap();

    assert!(store.task(TaskId(1)).await.unwrap().is_some());
    assert!(store.task(TaskId(2)).await.unwrap().is_none());
}

#[tokio::test]
async fn a_pushed_create_adopts_the_server_id_and_keeps_its_labels() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(4242, "buy milk")))
        .expect(1)
        .mount(&server)
        .await;
    // Labels do not travel in the task body, so the create has to follow up.
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/4242/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": 7})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut new_task = task(0, "buy milk");
    new_task.labels = vec![label(7, "errands")];
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(new_task),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    // Two entries: the create, and the label attach queued behind it. A task write
    // cannot carry labels, so one entry could not have done both in one request.
    assert_eq!(report.sent, 2);
    assert!(store.task(provisional).await.unwrap().is_none());
    let stored = store.task(TaskId(4242)).await.unwrap().expect("the task");
    assert_eq!(stored.title, "buy milk");
    assert_eq!(
        stored.labels.len(),
        1,
        "the label was lost between the create and the store"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_pushed_create_carries_its_description_verbatim() {
    // `tui-do add -d` / `--description-file` puts the text on the task and nowhere
    // else, so the create's body is the only way it reaches the server. A mock that
    // only matches the exact text answers 201; anything else falls through to a 404,
    // which is a rejection and fails the assertion below.
    let description = "# Plan\n\nShip +Personal tomorrow.\n\n    <b>indented</b>\n\n- one";
    let server = MockServer::start().await;
    let mut echoed = task_json(4243, "write the plan");
    echoed["description"] = json!(description);
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .and(body_partial_json(json!({ "description": description })))
        .respond_with(ResponseTemplate::new(201).set_body_json(echoed))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .queue(Mutation::CreateTask {
            task: Box::new(Task {
                description: description.to_string(),
                ..task(0, "write the plan")
            }),
        })
        .await
        .unwrap();
    let queued = store.pending(None).await.unwrap();
    match &queued[0].mutation {
        Mutation::CreateTask { task } => assert_eq!(task.description, description),
        other => panic!("expected a create, got {other:?}"),
    }

    let (sync, _rx) = engine(&server, &store);
    sync.push().await.unwrap();
    assert_eq!(
        store.pending_count().await.unwrap(),
        0,
        "the create was not accepted"
    );
    let adopted = store.task(TaskId(4243)).await.unwrap().expect("adopted");
    assert_eq!(adopted.description, description);
}

#[tokio::test]
async fn a_pushed_create_announces_the_id_it_was_given() {
    // The store swaps the provisional id in its own rows and in anything still queued.
    // What it cannot reach is the interface, which holds that id in its list, its
    // selection and its undo stack. An edit asks for a push-only pass, which ends in
    // `Pushed` and never reloads -- so without this event the next edit is sent as
    // `POST /tasks/-1` and answered `404 This task does not exist`.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(4242, "buy milk")))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "buy milk")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject();

    let (sync, mut rx) = engine(&server, &store);
    sync.push().await.unwrap();

    let seen = events(&mut rx);
    assert!(
        seen.contains(&SyncEvent::Adopted {
            provisional,
            assigned: Subject::Task(TaskId(4242)),
        }),
        "a create that the server named must say so; saw {seen:?}"
    );
}

#[tokio::test]
async fn a_label_create_is_sent_and_takes_the_id_the_server_gave_it() {
    // The first attempt writes without reading: a create that has never been sent has no
    // earlier attempt of its own to find, and adopting a label another box legitimately
    // created would silently merge two users' intentions.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 41, "title": "next"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);
    let labels = store
        .labels(LabelFilter::default(), LabelSort::default())
        .await
        .unwrap();
    assert_eq!(
        labels.len(),
        1,
        "the provisional row is gone; saw {labels:?}"
    );
    assert_eq!(labels[0].id, LabelId(41));

    let seen = events(&mut rx);
    assert!(
        seen.contains(&SyncEvent::Adopted {
            provisional,
            assigned: Subject::Label(LabelId(41)),
        }),
        "a label the server named must say so; saw {seen:?}"
    );
}

#[tokio::test]
async fn a_retried_label_create_adopts_the_one_the_lost_response_made() {
    // Measured on dev 2026-08-29: creating the same title twice answers 201 twice with
    // two different ids, and nothing in the response says which. So a create that has
    // already failed once looks before it writes -- and finding its own earlier attempt
    // is the whole point. `is_already_done` cannot help here and deliberately has no arm
    // for a label create.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels")))
        .and(query_param("s", "next"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![json!({"id": 41, "title": "next"})]),
        )
        .expect(1)
        .mount(&server)
        .await;
    // No PUT mock at all: a second create is a test failure, not a fallback.

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    // One failed attempt, which is what arms the read. `Retry-After: 0` is the server's
    // own way of saying "try again now", and it is how the entry is put past its backoff
    // without the suite sleeping through the five-second first step.
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    let labels = store
        .labels(LabelFilter::default(), LabelSort::default())
        .await
        .unwrap();
    assert_eq!(labels.len(), 1, "one label, not two; saw {labels:?}");
    assert_eq!(labels[0].id, LabelId(41));
}

#[tokio::test]
async fn a_retried_label_create_whose_read_finds_nothing_still_creates_it() {
    // The other half of the reason the read exists. When the first attempt never reached
    // the server -- a connect timeout, a DNS failure -- there is no earlier attempt to
    // find, and the retry must go on and create the label. An empty answer is a fact
    // about the server, not a failure and not a reason to give up: treating it as either
    // would drop the user's label on the floor every time their connection dropped
    // before the request went out.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels")))
        .and(query_param("s", "next"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(Vec::<serde_json::Value>::new()),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 41, "title": "next"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    let labels = store
        .labels(LabelFilter::default(), LabelSort::default())
        .await
        .unwrap();
    assert_eq!(labels.len(), 1, "the label is created, not lost");
    assert_eq!(labels[0].id, LabelId(41));
}

#[tokio::test]
async fn an_edit_queued_behind_a_create_reaches_the_real_task() {
    // The user types a task and renames it before the connection comes back. The rename
    // has to arrive at the id the server assigned, not the provisional one.
    let server = MockServer::start().await;
    // The rename is renumbered onto the id the server assigned, so that is the copy
    // the push reads before writing.
    mount_task_read(&server, 4242, "buy milk").await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(4242, "buy milk")))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/4242")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(4242, "buy oat milk")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "buy milk")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(provisional.get(), "buy milk")),
            after: Box::new(task(provisional.get(), "buy oat milk")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 2);
    assert_eq!(
        store.task(TaskId(4242)).await.unwrap().unwrap().title,
        "buy oat milk"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn an_edit_that_changes_labels_sends_them_through_their_own_endpoints() {
    // `POST /tasks/{id}` ignores the body's labels. Without this the change would show
    // locally, never reach the server, and vanish at the next pull.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(1, "chores")))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": 7})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/1/labels/9")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"message": "ok"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut before = task(1, "chores");
    before.labels = vec![label(9, "old")];
    store.upsert_tasks(vec![before.clone()]).await.unwrap();
    let mut after = task(1, "chores");
    after.labels = vec![label(7, "errands")];
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(before),
            after: Box::new(after),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    // The edit, the attach and the detach: three entries, three requests.
    assert_eq!(sync.push().await.unwrap().sent, 3);

    let stored = store.task(TaskId(1)).await.unwrap().unwrap();
    assert_eq!(stored.labels.len(), 1);
    assert_eq!(stored.labels[0].id, LabelId(7));
}

#[tokio::test]
async fn a_rejected_change_is_rolled_back_and_the_user_is_told() {
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 4001,
            "message": "The task title cannot be empty."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1);
    assert_eq!(report.sent, 0);
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().title,
        "original",
        "a refused change was left on screen"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);

    let rejection = events(&mut rx)
        .into_iter()
        .find(|event| matches!(event, SyncEvent::Rejected { .. }))
        .expect("the user has to be told their edit was undone");
    match rejection {
        SyncEvent::Rejected {
            subject, message, ..
        } => {
            assert_eq!(subject, Subject::Task(TaskId(1)));
            assert!(message.contains("title cannot be empty"), "{message}");
        }
        other => panic!("wrong event: {other:?}"),
    }
}

#[tokio::test]
async fn a_rejection_takes_the_edits_queued_behind_it_for_that_task() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code": 4003, "message": "You do not have write access to this project."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "first edit")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "first edit")),
            after: Box::new(task(1, "second edit")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 2, "the second edit was built on the first");
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().title,
        "original"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_push_does_not_revert_what_another_box_changed() {
    // The fleet case. Box A pulled task 1 while it was called "original", the user set a
    // priority on it, and in between box B renamed it on the server. Vikunja replaces the
    // task from the request body and has no conditional write, so sending box A's stale
    // copy would put the old title back and box B's rename would vanish with nothing to
    // show it ever existed.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "renamed by another box").await;
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
    let recorder = std::sync::Arc::clone(&sent);
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(move |request: &wiremock::Request| {
            recorder
                .lock()
                .expect("the recorder is not poisoned")
                .push(request.body_json().expect("a JSON body"));
            ResponseTemplate::new(200).set_body_json(task_json(1, "renamed by another box"))
        })
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut before = task(1, "original");
    let mut after = task(1, "original");
    after.priority = 4;
    store.upsert_tasks(vec![before.clone()]).await.unwrap();
    before.updated = Some("2026-08-01T10:00:00Z".parse::<jiff::Timestamp>().unwrap()).into();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(before),
            after: Box::new(after),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();
    assert_eq!(report.sent, 1);

    let body = sent.lock().expect("the recorder is not poisoned").clone();
    let body = body.first().expect("one write was sent").clone();
    assert_eq!(
        body["title"], "renamed by another box",
        "the push sent a stale title and reverted another box's rename"
    );
    assert_eq!(body["priority"], 4, "the user's own change did not survive");
}

#[tokio::test]
async fn a_genuine_collision_is_written_and_the_user_is_told() {
    // Both boxes changed the *same* field. The user's value wins -- they are the one
    // sitting there, and refusing it would lose what they just typed -- but overwriting
    // someone in silence is how a fleet loses work nobody can account for.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "renamed by another box").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(1, "renamed here")))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "renamed here")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);

    let overwrote = events(&mut rx)
        .into_iter()
        .find_map(|event| match event {
            SyncEvent::Overwrote { fields, .. } => Some(fields),
            _ => None,
        })
        .expect("a collision on the title should have been reported");
    assert_eq!(overwrote, vec!["title".to_string()]);
}

#[tokio::test]
async fn a_server_failure_keeps_the_queue_and_the_local_change() {
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "edited")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 0);
    assert_eq!(report.rejected, 0);
    assert_eq!(report.deferred, 1);
    assert!(!report.is_complete());
    // The edit is still on screen and still queued: a 500 is not an answer.
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().title,
        "edited"
    );
    let pending = store.pending(None).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].attempts, 1);
    assert!(pending[0].last_error.is_some());
}

#[tokio::test]
async fn a_failure_stops_that_tasks_own_queue() {
    // Order is the contract *within* a task. Sending the second change while the first is
    // unsent would leave the server in a state the queue never described.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "restarting"})))
        // Once, not twice: the second edit to this task must not be tried after the first
        // failed.
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "first")]).await.unwrap();
    for (before, after) in [("first", "first edited"), ("first edited", "twice edited")] {
        store
            .queue(Mutation::UpdateTask {
                before: Box::new(task(1, before)),
                after: Box::new(task(1, after)),
            })
            .await
            .unwrap();
    }

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 0);
    assert_eq!(report.deferred, 2, "both are still waiting");
    assert_eq!(store.pending_count().await.unwrap(), 2);
}

#[tokio::test]
async fn a_failed_entry_waits_before_it_is_tried_again() {
    // `attempts` was counted from the first commit and never read, so a failing entry was
    // retried at full speed on every pass. The only thing keeping that from being a hot
    // loop against a struggling server was the thirty-second floor on the sync timer.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "restarting"})))
        // Once across two passes: the second pass must find it still inside its backoff.
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "first")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "first")),
            after: Box::new(task(1, "edited")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().deferred, 1);

    let health = store.queue_health().await.unwrap();
    assert_eq!(health.queued, 1);
    assert_eq!(health.failing, 1, "the user is owed more than a count");
    assert!(health.last_error.is_some());

    // A second pass right away must not touch the server again.
    assert_eq!(sync.push().await.unwrap().deferred, 1);
    assert_eq!(store.pending_count().await.unwrap(), 1);
}

#[tokio::test]
async fn a_pass_the_user_asked_for_does_not_wait_out_a_backoff() {
    // Driving F7 on 2026-08-30: a create that failed while the address was unroutable
    // came due fourteen seconds after the startup pass had already looked at it, so
    // nothing tried again for five minutes -- with the status line saying `failing`, the
    // network long since fixed, and no key that would do anything about it. The backoff
    // is right for a server that is down and wrong for a user who has just fixed their
    // end, and pressing `r` is the only way they have of saying which it is.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "restarting"})))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "first")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "first")),
            after: Box::new(task(1, "edited")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().deferred, 1, "the first failure");

    // The scheduled pass leaves it alone, which is the behaviour being kept.
    let scheduled = sync.push().await.unwrap();
    assert_eq!(scheduled.sent, 0);
    assert_eq!(
        scheduled.deferred, 1,
        "a timer must not turn a backoff into a request every five minutes"
    );

    // The one the user asked for tries it anyway. It fails again -- the mock still 503s
    // -- so what is being asserted is that the *attempt* happened: `attempts` moved.
    let before = store.queue_health().await.unwrap();
    let asked = sync.push_with(Backoff::Ignore).await.unwrap();
    assert_eq!(
        asked.deferred, 1,
        "still refused, but on this pass's own answer"
    );
    let after = store.queue_health().await.unwrap();
    assert!(
        after.last_error.is_some() && before.queued == after.queued,
        "the entry survives its retry"
    );
    assert_eq!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == format!("{API}/tasks/1") && r.method.as_str() == "POST")
            .count(),
        2,
        "two attempts: the first failure and the one the user asked for. The scheduled \
         pass between them made no request"
    );
}

#[tokio::test]
async fn a_failure_does_not_hold_back_another_tasks_changes() {
    // Ordering across *different* tasks is not a contract -- two edits to two tasks have
    // no causal relationship -- and treating it as one meant a single unreachable task
    // held back every other change the user had made. On a fleet, where a box can carry a
    // long backlog, that is the difference between one stuck task and a box that has
    // quietly stopped syncing.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    mount_task_read(&server, 2, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "restarting"})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/2")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(2, "second edited")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![task(1, "first"), task(2, "second")])
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "first")),
            after: Box::new(task(1, "first edited")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(2, "second")),
            after: Box::new(task(2, "second edited")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1, "the reachable task's edit should have gone");
    assert_eq!(report.deferred, 1, "only the failing one is still queued");
    assert_eq!(store.pending_count().await.unwrap(), 1);
}

#[tokio::test]
async fn a_pass_pushes_before_it_pulls() {
    // Otherwise the pull returns the server's pre-edit copy, which then has to be
    // skipped -- and the store spends the gap showing something it has to undo.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    mount_pull(&server, vec![task_json(1, "edited")]).await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(1, "edited")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "original")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "original")),
            after: Box::new(task(1, "edited")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.once().await.unwrap();

    assert_eq!(report.push.sent, 1);
    assert_eq!(report.pull.skipped, 0, "the change had already been sent");
    assert_eq!(report.pull.tasks, 1);
    assert!(events(&mut rx)
        .iter()
        .any(|event| matches!(event, SyncEvent::Finished(_))));
}

#[tokio::test]
async fn a_delete_is_sent_and_clears_the_queue() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"message": "ok"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "gone")]).await.unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(task(1, "gone")),
        })
        .await
        .unwrap();
    // Gone from the screen before the request is even made.
    assert!(store.task(TaskId(1)).await.unwrap().is_none());

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn project_views_are_fetched_on_demand_rather_than_in_every_pull() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/projects/1/views")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([
                    {"id": 11, "project_id": 1, "title": "List", "view_kind": "list"},
                    {"id": 12, "project_id": 1, "title": "Kanban", "view_kind": "kanban"}
                ]))
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .upsert_projects(vec![Project {
            id: ProjectId(1),
            title: "Work".into(),
            ..Project::default()
        }])
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.pull_project_views(ProjectId(1)).await.unwrap(), 2);

    let stored = store.project(ProjectId(1)).await.unwrap().unwrap();
    assert_eq!(stored.views.len(), 2);
}

#[tokio::test]
async fn a_create_whose_label_attach_fails_is_not_sent_twice() {
    // The reason one entry may only ever be one request. If a create attached its own
    // labels, a transient failure on the attach would leave the entry queued with the
    // task already on the server, and the retry would create it a second time --
    // `PUT /projects/{id}/tasks` has no idempotency key to save us.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(4242, "buy milk")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/4242/labels")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "restarting"})))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut new_task = task(0, "buy milk");
    new_task.labels = vec![label(7, "errands")];
    store
        .queue(Mutation::CreateTask {
            task: Box::new(new_task),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let first = sync.push().await.unwrap();
    assert_eq!(first.sent, 1, "the create landed");
    assert_eq!(first.deferred, 1, "the attach did not");

    // The retry must resume at the attach. `.expect(1)` on the create is the assertion:
    // wiremock fails the test on drop if it was called twice.
    let second = sync.push().await.unwrap();
    assert_eq!(second.sent, 0);
    assert_eq!(second.deferred, 1);

    let stored = store.task(TaskId(4242)).await.unwrap().expect("the task");
    assert_eq!(
        stored.labels.len(),
        1,
        "settling the create cascaded away a label attached locally"
    );
    assert_eq!(store.pending_count().await.unwrap(), 1);
}

#[tokio::test]
async fn a_delete_the_server_has_already_done_is_not_undone() {
    // Another device deleted the same task first, so the DELETE answers 404. That is
    // the outcome the user asked for. Rolling it back would resurrect the task and toast
    // "this task does not exist" while it reappeared in front of them.
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "code": 4002, "message": "This task does not exist."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "gone")]).await.unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(task(1, "gone")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 0);
    assert_eq!(report.sent, 1);
    assert!(
        store.task(TaskId(1)).await.unwrap().is_none(),
        "a deleted task came back"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert!(
        !events(&mut rx)
            .iter()
            .any(|event| matches!(event, SyncEvent::Rejected { .. })),
        "nothing went wrong, so nothing should be reported as having gone wrong"
    );
}

#[tokio::test]
async fn detaching_a_label_that_is_already_gone_is_not_undone() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/1/labels/9")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "code": 4004, "message": "This label does not exist."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut tagged = task(1, "chores");
    tagged.labels = vec![label(9, "old")];
    store.upsert_tasks(vec![tagged]).await.unwrap();
    store
        .queue(Mutation::DetachLabel {
            task: TaskId(1),
            label: Box::new(label(9, "old")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 0);
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().labels.len(),
        0,
        "a label the user removed was put back"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn detaching_a_label_the_server_answers_403_for_is_not_undone() {
    // Measured against dev, and the reason this arm exists: detaching a label that is
    // already detached answers `403 Forbidden` with no code and no message beyond the
    // word. The obvious reading is 404, and a client that assumes it undoes the detach
    // the user asked for every time a lost response makes the push replay.
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/1/labels/9")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code": 0, "message": "Forbidden"
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut tagged = task(1, "chores");
    tagged.labels = vec![label(9, "old")];
    store.upsert_tasks(vec![tagged]).await.unwrap();
    store
        .queue(Mutation::DetachLabel {
            task: TaskId(1),
            label: Box::new(label(9, "old")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 0);
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().labels.len(),
        0,
        "a label the user removed was put back"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn attaching_a_label_that_is_already_attached_is_not_undone() {
    // Also measured: `400` with Vikunja's code 8001. A 4xx is otherwise final, so
    // without this arm a replayed attach rolls the label back off the task.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/labels")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 8001, "message": "This label already exists on the task."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut tagged = task(1, "chores");
    tagged.labels = vec![label(9, "urgent")];
    store.upsert_tasks(vec![tagged]).await.unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(1),
            label: Box::new(label(9, "urgent")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 0);
    assert_eq!(
        store.task(TaskId(1)).await.unwrap().unwrap().labels.len(),
        1,
        "a label the user added was taken back off"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_different_400_on_an_attach_is_still_a_rejection() {
    // The arm is keyed on Vikunja's code, not on the status: a 400 that means something
    // else must still roll back and tell the user.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/labels")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 4001, "message": "The label title cannot be empty."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut tagged = task(1, "chores");
    tagged.labels = vec![label(9, "urgent")];
    store.upsert_tasks(vec![tagged]).await.unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(1),
            label: Box::new(label(9, "urgent")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_refused_label_create_takes_the_attaches_that_named_it() {
    // The attach's subject is the *task*, not the label -- same-subject filtering on the
    // rejected `CreateLabel` cannot find it, and leaving it queued sends an attach for a
    // label id no server has ever heard of.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"code": 4001, "message": "invalid"})),
        )
        .mount(&server)
        .await;
    // Never actually called if the widening works: the attach dies with the create it
    // depended on, rather than going out and being independently rejected (which would
    // pass this test for the wrong reason -- a lost response for a different reason).
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/7/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": -1})))
        .expect(0)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(7, "errand")]).await.unwrap();
    store
        .queue(Mutation::CreateLabel {
            // A fresh store hands out `LabelId(-1)` for its first provisional label --
            // see `next_local_label_id` -- which is what lets the attach below name it
            // before the create has answered.
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(7),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.push().await.unwrap();

    assert!(
        store.pending(None).await.unwrap().is_empty(),
        "an attach naming a label the server refused to create is still queued"
    );
    assert!(
        store
            .task(TaskId(7))
            .await
            .unwrap()
            .unwrap()
            .labels
            .is_empty(),
        "the discarded attach's local half -- the task_labels row -- was left behind"
    );
}

#[tokio::test]
async fn a_deferred_label_create_holds_back_the_attach_that_named_it() {
    // The other half of the case above, and the one that survived twelve reviews: a
    // create the server *deferred* -- a 500, a 429, a timeout -- must hold its attach
    // back just as a refused one discards it. Blocking is by subject, and the attach's
    // subject is the *task*, so nothing stopped it going out on the same pass naming
    // label `-1`. The server answers 404 or 403, which is a 4xx, which rejects the attach
    // permanently and takes every other entry for that task with it -- an unrelated edit
    // the user made in the meantime included -- while the create then succeeds and leaves
    // a label attached to nothing.
    //
    // Asserted as "the request was never made", not "a guard was consulted": the guard
    // could be right and the wire still wrong.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/7/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": -1})))
        .expect(0)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(7, "errand")]).await.unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(7),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 0);
    assert_eq!(report.rejected, 0, "nothing was refused, only deferred");
    assert_eq!(
        report.deferred, 2,
        "both the create and the attach behind it are still waiting"
    );
    assert_eq!(
        store.pending(None).await.unwrap().len(),
        2,
        "the attach was sent or discarded instead of waiting for its label to exist"
    );
    assert_eq!(
        store.task(TaskId(7)).await.unwrap().unwrap().labels.len(),
        1,
        "the user's optimistic attach was rolled back off the task"
    );
}

#[tokio::test]
async fn a_label_create_inside_its_backoff_still_holds_its_attach_back() {
    // The same failure one pass later, and the one blocking-on-deferral alone does not
    // reach. A deferred create is given a `next_attempt_at` five seconds out; the attach
    // behind it was only blocked, so it keeps its own null one. On the next pass -- and
    // any edit asks for one -- the create is skipped as not due and never reaches the
    // arm that blocks it, while the attach is due and unblocked. So a not-due entry has
    // to block what depends on it exactly as a deferred one does.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/7/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": -1})))
        .expect(0)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(7, "errand")]).await.unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(7),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.push().await.unwrap();
    // Straight into the next pass, well inside the five-second floor.
    let second = sync.push().await.unwrap();

    assert_eq!(second.sent, 0, "something went out while the create waits");
    assert_eq!(second.rejected, 0);
    assert_eq!(second.deferred, 2, "both are still queued");
}

#[tokio::test]
async fn a_deferred_label_create_does_not_hold_back_an_unrelated_task() {
    // The repair above must not undo what per-subject blocking exists to provide. Only
    // entries that would *send* the phantom id are held; a task that has nothing to do
    // with the label drains on the same pass.
    let server = MockServer::start().await;
    mount_task_read(&server, 2, "original").await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/7/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": -1})))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/2")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(2, "second edited")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![task(7, "errand"), task(2, "second")])
        .await
        .unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(7),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(2, "second")),
            after: Box::new(task(2, "second edited")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(
        report.sent, 1,
        "the unrelated task's edit was held back by a label it never mentions"
    );
    assert_eq!(
        report.deferred, 2,
        "the create and its attach, and nothing else"
    );
}

#[tokio::test]
async fn a_rejected_task_does_not_widen_into_entries_that_merely_mention_it() {
    // The widening exists only for a rejected *label* create -- a rejected task must keep
    // the narrow, same-subject blast radius it always had. An `AttachLabel` for a
    // different task, naming the same label the rejected task carried in its own edit,
    // has to survive: `references` is never even consulted unless the rejected subject is
    // a label.
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "original").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 4001, "message": "The task title cannot be empty."
        })))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/2/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": 9})))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let mut before = task(1, "original");
    before.labels = vec![label(9, "urgent")];
    store
        .upsert_tasks(vec![before.clone(), task(2, "other")])
        .await
        .unwrap();
    let mut after = task(1, "");
    after.labels = vec![label(9, "urgent")];
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(before),
            after: Box::new(after),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(2),
            label: Box::new(label(9, "urgent")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1, "only the task edit was rejected");
    assert_eq!(
        report.sent, 1,
        "the attach on a different task names the same label but must still go out"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_task_edit_survives_the_rejected_create_of_a_label_it_still_names() {
    // The reachable case `references` must answer `false` for: `Mutation::decompose`
    // guarantees `before.labels == after.labels` for any queued `UpdateTask`, so a rename
    // queued after attaching a not-yet-created label carries that label's provisional id
    // in `after.labels` too -- not hypothetically, every such rename does. Discarding it
    // because it "mentions" the rejected label would destroy a title the user actually
    // typed, for a field the server never reads off a task write to begin with.
    let server = MockServer::start().await;
    mount_task_read(&server, 7, "errand").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/7")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(7, "renamed")))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"code": 4001, "message": "invalid"})),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(7, "errand")]).await.unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")), // LabelId(-1); see the sibling test above.
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(7),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();
    let mut before = task(7, "errand");
    before.labels = vec![label(-1, "next")];
    let mut after = task(7, "renamed");
    after.labels = vec![label(-1, "next")];
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(before),
            after: Box::new(after),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(
        report.rejected, 2,
        "the create, and the attach it made possible"
    );
    assert_eq!(report.sent, 1, "the rename must still reach the server");
    assert_eq!(
        store.task(TaskId(7)).await.unwrap().unwrap().title,
        "renamed",
        "an edit that merely named the rejected label in its own labels list was discarded"
    );
    assert!(
        store
            .task(TaskId(7))
            .await
            .unwrap()
            .unwrap()
            .labels
            .is_empty(),
        "a provisional label id the create never got to define was written back locally"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_create_that_names_a_missing_project_is_still_a_rejection() {
    // The narrow reading of 404: it means the *project* is gone, not that the task is
    // already created, so this one does roll back.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "code": 3001, "message": "This project does not exist."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "orphan")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1);
    assert!(store
        .task(created.mutation.subject().task().unwrap())
        .await
        .unwrap()
        .is_none());
    assert!(events(&mut rx)
        .iter()
        .any(|event| matches!(event, SyncEvent::Rejected { .. })));
}

/// What the mock was asked for, as a query string.
fn filters_asked_for(requests: &[wiremock::Request]) -> Vec<String> {
    requests
        .iter()
        .filter(|request| request.url.path().ends_with("/tasks"))
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "filter")
                .map(|(_, value)| value.into_owned())
        })
        .collect()
}

#[tokio::test]
async fn an_incremental_pull_with_no_watermark_fetches_everything() {
    // Every first run. There is nothing to ask "since", and "since the epoch" is the
    // whole listing anyway -- so it is a full pull, and it says so rather than
    // reporting an incremental one that quietly did not skip anything.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "still there")]).await;
    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![task(1, "still there"), task(2, "deleted elsewhere")])
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.pull_with(Reach::Incremental).await.unwrap();

    assert_eq!(report.reach, Reach::Full);
    assert!(
        filters_asked_for(&server.received_requests().await.unwrap()).is_empty(),
        "asked the server to filter with no watermark to filter by"
    );
    assert!(
        store.task(TaskId(2)).await.unwrap().is_none(),
        "it retained"
    );
}

#[tokio::test]
async fn an_incremental_pull_asks_only_for_what_changed_since_the_watermark() {
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "edited since")]).await;
    let store = Store::in_memory().unwrap();
    let watermark = "2026-08-25T12:00:00Z".parse::<jiff::Timestamp>().unwrap();
    store
        .set_state(LAST_PULL, watermark.to_string())
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.pull_with(Reach::Incremental).await.unwrap();

    assert_eq!(report.reach, Reach::Incremental);
    // Two minutes before the watermark, not at it: the watermark comes from this
    // machine's clock and `updated` from the server's, and the two disagreeing by a few
    // seconds would drop a task in the gap permanently -- the next pull asks from an
    // even later point. Re-fetching a handful of already-stored tasks costs one page.
    assert_eq!(
        filters_asked_for(&server.received_requests().await.unwrap()),
        vec!["updated > '2026-08-25T11:58:00Z'".to_string()],
    );
}

#[tokio::test]
async fn an_incremental_pull_does_not_delete_what_it_did_not_mention() {
    // The whole reason `Reach` exists. A filtered listing names what changed, and every
    // unchanged task is absent from it -- so retaining against that list would erase all
    // but the last few days of the user's tasks in one pass.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "edited since")]).await;
    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![
            task(1, "edited since"),
            task(2, "untouched for months"),
            task(3, "deleted elsewhere"),
        ])
        .await
        .unwrap();
    store
        .set_state(LAST_PULL, jiff::Timestamp::now().to_string())
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.pull_with(Reach::Incremental).await.unwrap();

    assert_eq!(report.removed, 0);
    assert!(store.task(TaskId(2)).await.unwrap().is_some());
    // And the documented cost, asserted so that it is a decision rather than a surprise:
    // a task deleted in another client survives an incremental pull. `R` is what removes
    // it.
    assert!(store.task(TaskId(3)).await.unwrap().is_some());
}

#[tokio::test]
async fn only_a_full_pull_says_that_deletions_have_been_reconciled() {
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "still there")]).await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    sync.pull().await.unwrap();
    let reconciled = store.last_reconcile().await.unwrap().expect("a full pull");

    // The incremental pull that follows advances the watermark -- everything up to now
    // has been seen -- without advancing the reconcile stamp, because it could not have
    // noticed a deletion.
    sync.pull_with(Reach::Incremental).await.unwrap();

    assert_eq!(store.last_reconcile().await.unwrap(), Some(reconciled));
    assert!(
        store.last_pull().await.unwrap().unwrap() >= reconciled,
        "the watermark did not move"
    );
}

#[tokio::test]
async fn the_watermark_is_stamped_from_before_the_requests_not_after() {
    // A task edited while the pages were being fetched may or may not have landed in one
    // of them. A watermark taken at the end would put it in the past of a pull that
    // never saw it, so the next incremental pull would skip it and it would stay wrong
    // until a full one ran.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "a task")]).await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    let before = jiff::Timestamp::now();
    sync.pull().await.unwrap();
    let after = jiff::Timestamp::now();

    let stamped = store.last_pull().await.unwrap().expect("a watermark");
    assert!(stamped >= before && stamped <= after);
}

#[tokio::test]
async fn a_label_update_replays_the_edit_onto_the_servers_copy() {
    // Read, merge, write -- the same as an `UpdateTask` and for the same reasons. A
    // partial body clears what it omits (measured on dev 2026-08-29: a `POST /labels/12`
    // carrying only `title` cleared `hex_color` to ""), and Vikunja has no conditional
    // write, so a body assembled from what this box last saw reverts whatever another box
    // changed since.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": 41, "title": "next", "hex_color": "4287f5", "description": ""}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/labels/41")))
        // The assertion that matters: the local `before` and `after` both say `aaaaaa`,
        // and the request has to carry the server's `4287f5` -- the colour another box
        // set, which a rename must not revert.
        .and(body_partial_json(
            json!({"id": 41, "title": "next up", "hex_color": "4287f5"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": 41, "title": "next up", "hex_color": "4287f5", "description": ""}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let was = Label {
        id: LabelId(41),
        title: "next".into(),
        hex_color: "aaaaaa".into(),
        ..Label::default()
    };
    store.upsert_labels(vec![was.clone()]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(was.clone()),
            after: Box::new(Label {
                title: "next up".into(),
                ..was
            }),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);

    // The server's answer is stored, so the colour the merge preserved is what the label
    // picker shows -- without this the local row still reads `aaaaaa` until the next pull.
    let stored = store.label(LabelId(41)).await.unwrap().expect("the label");
    assert_eq!(stored.title, "next up");
    assert_eq!(stored.hex_color, "4287f5");
}

#[tokio::test]
async fn a_genuine_label_collision_is_written_and_the_user_is_told() {
    // Both boxes renamed the same label. The user's value wins -- refusing would lose what
    // they just typed -- but the field is named, because overwriting someone in silence is
    // how a fleet loses work nobody can account for. The subject is a `Subject`, not a
    // `TaskId`: a label is a thing that can be overwritten too.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"id": 41, "title": "renamed by another box"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": 41, "title": "renamed here"})),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_labels(vec![label(41, "next")]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(41, "next")),
            after: Box::new(label(41, "renamed here")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);

    let overwrote = events(&mut rx)
        .into_iter()
        .find_map(|event| match event {
            SyncEvent::Overwrote { subject, fields } => Some((subject, fields)),
            _ => None,
        })
        .expect("a collision on the title should have been reported");
    assert_eq!(
        overwrote,
        (Subject::Label(LabelId(41)), vec!["title".to_string()])
    );
}

#[tokio::test]
async fn renaming_a_label_that_is_already_gone_is_not_undone() {
    // Measured on dev 2026-08-29: renaming a label another box deleted answers `404` with
    // Vikunja code `8002`, "This label does not exist." A 4xx is otherwise final, so
    // without the arm a replayed rename rolls the local row back to a title the user
    // deliberately changed -- and toasts an error for a label that no longer exists to
    // have a title at all.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "code": 8002, "message": "This label does not exist."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_labels(vec![label(41, "next")]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(41, "next")),
            after: Box::new(label(41, "next up")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 0);
    assert_eq!(report.sent, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert_eq!(
        store
            .label(LabelId(41))
            .await
            .unwrap()
            .expect("the local row")
            .title,
        "next up",
        "a rename the user asked for was rolled back"
    );
    assert!(
        !events(&mut rx)
            .iter()
            .any(|event| matches!(event, SyncEvent::Rejected { .. })),
        "nothing went wrong, so nothing should be reported as having gone wrong"
    );
}

#[tokio::test]
async fn a_different_404_on_a_label_rename_is_still_a_rejection() {
    // The arm is keyed on Vikunja's code, not on the status alone: a 404 that means
    // something else must still roll back and tell the user, exactly as the attach arm
    // does.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "code": 4001, "message": "Something else is missing."
        })))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_labels(vec![label(41, "next")]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(41, "next")),
            after: Box::new(label(41, "next up")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1);
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert_eq!(
        store
            .label(LabelId(41))
            .await
            .unwrap()
            .expect("the local row")
            .title,
        "next",
        "a rejected rename must put the old title back"
    );
    assert!(events(&mut rx)
        .iter()
        .any(|event| matches!(event, SyncEvent::Rejected { .. })));
}

#[tokio::test]
async fn a_label_rename_does_not_store_the_answer_while_another_edit_is_queued() {
    // The same guard `Sent::Updated` has. Two renames queued back to back: the first
    // one's answer describes a label the second has already moved past, so storing it
    // would briefly undo an edit the user can see on screen.
    //
    // The first write has to *succeed* for the guard to be reached at all, which is the
    // whole shape of this test. An unconditional 500 would look like it exercised this and
    // would not: a 500 is not permanent, so the first entry defers, its subject goes into
    // `blocked`, the second entry is skipped by the drain's filter, and
    // `Sent::LabelUpdated` is never constructed. The closing assertion would then be
    // reading the value applied optimistically at queue time and would hold with the guard
    // deleted.
    //
    // So: 200 once with a *stale* body -- "once", which is exactly what the first entry
    // asked for and what the second has already moved past -- then 500 for the second
    // entry, which leaves it queued and keeps the guard's condition true.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 41, "title": "next"})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 41, "title": "once"})))
        .up_to_n_times(1)
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/labels/41")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .with_priority(5)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_labels(vec![label(41, "next")]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(41, "next")),
            after: Box::new(label(41, "once")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(41, "once")),
            after: Box::new(label(41, "twice")),
        })
        .await
        .unwrap();

    assert!(
        store.is_pending_label(LabelId(41)).await.unwrap(),
        "a queued rename has to be findable by its subject, or the guard cannot fire"
    );
    // And a label nothing is queued for is not pending, or the guard would never let an
    // answer be stored at all.
    assert!(!store.is_pending_label(LabelId(9)).await.unwrap());

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    // The first write landed, so `deliver` reached the arm that stores the answer -- which
    // is the precondition for this test meaning anything.
    assert_eq!(report.sent, 1, "the first rename never reached the server");
    assert_eq!(
        report.deferred, 1,
        "the second rename has to still be queued, or the guard's condition is false"
    );
    assert_eq!(
        store
            .label(LabelId(41))
            .await
            .unwrap()
            .expect("the local row")
            .title,
        "twice",
        "the first rename's answer was stored over the second edit"
    );
}

/// BUG-3: a push that is aborted mid-request must not look like it is still running, and
/// must not leave the runtime free to send the same entry again.
///
/// Driven by hand on 2026-08-31 against a paused dev container: quitting while a create was
/// in flight produced two tasks, ids 3889 and 3891, both `Bug #3 - pause container test`.
/// Vikunja has no idempotency key and `CreateTask` has no read-before-retry the way
/// `CreateLabel` does, so the only defence is never to send it twice -- which means the
/// runtime has to be able to tell that a push is mid-flight.
#[tokio::test]
async fn an_aborted_push_reports_that_it_is_no_longer_pushing() {
    let server = MockServer::start().await;
    // A create the server takes its time over, so the abort lands mid-request.
    Mock::given(method("PUT"))
        .and(path("/api/v1/projects/1/tasks"))
        .respond_with(
            ResponseTemplate::new(201)
                .set_delay(std::time::Duration::from_secs(30))
                .set_body_json(serde_json::json!({"id": 77, "project_id": 1, "title": "t"})),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .upsert_projects(vec![Project {
            id: ProjectId(1),
            title: "Work".to_string(),
            ..Project::default()
        }])
        .await
        .unwrap();
    store
        .queue(Mutation::CreateTask {
            task: Box::new(Task {
                project_id: ProjectId(1),
                title: "in flight".to_string(),
                ..Task::default()
            }),
        })
        .await
        .unwrap();

    let (engine, _rx) = engine(&server, &store);
    let sync = Arc::new(engine);
    assert!(!sync.is_pushing(), "nothing has started yet");

    let running = tokio::spawn({
        let sync = Arc::clone(&sync);
        async move {
            let _ = sync.push().await;
        }
    });

    // Let it reach the request.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(
        sync.is_pushing(),
        "a push with a request outstanding must say so -- this is what the runtime reads \
         at quit to decide whether aborting is safe"
    );

    // Exactly what quitting used to do.
    running.abort();
    let _ = running.await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert!(
        !sync.is_pushing(),
        "the flag survived an abort. `Pushing` must clear on Drop, or the runtime waits \
         forever for a push that is already gone"
    );
}

#[tokio::test]
async fn a_retried_task_create_adopts_the_one_the_lost_response_made() {
    // The task half of `a_retried_label_create_adopts_the_one_the_lost_response_made`,
    // and it was missing while the label half existed.
    //
    // Driven on 2026-09-06 against dev, running the reconnect check: the container was
    // paused mid-create, the client timed out, the container was unpaused -- which let the
    // frozen request finish and create the task -- and the retry created it a second time.
    // Ids 3915 and 3916, six seconds apart, identical titles. 3916 was adopted and carried
    // the priority and the label queued behind it; 3915 was left on the server with
    // neither, belonging to nobody.
    //
    // A title is no more unique than a label's, and `PUT /projects/{id}/tasks` says nothing
    // about whether it has seen this body before, so a retry has to look first.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "whiskey"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![task_json(3915, "whiskey")]),
        )
        .expect(1)
        .mount(&server)
        .await;
    // No PUT mock: a second create is the bug, not a fallback.

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    // One failed attempt is what arms the read, exactly as it does for a label.
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert!(
        store.task(provisional).await.unwrap().is_none(),
        "the provisional row outlived the adoption"
    );
    let stored = store.task(TaskId(3915)).await.unwrap();
    assert!(
        stored.is_some(),
        "the retry did not adopt the task its own lost response made"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_retried_task_create_whose_read_finds_nothing_still_creates_it() {
    // The other half, and what stops the read above from swallowing a real create. When
    // the first attempt never reached the server -- a connect timeout, a DNS failure --
    // there is nothing of ours to find, and the retry must go on and make the task.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "whiskey"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(Vec::<serde_json::Value>::new()),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(77, "whiskey")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert!(store.task(TaskId(77)).await.unwrap().is_some());
}

#[tokio::test]
async fn a_retried_task_create_does_not_adopt_a_task_the_store_already_knows() {
    // The guard that makes the read safe, and the reason the task path needs one the label
    // path does not. A todo list may well hold the same title twice -- "water the plants"
    // last month and again today -- and adopting the older one would quietly merge a new
    // task into it, taking the priority and labels queued behind the create with it.
    //
    // Our own lost create is by construction a task this box has no row for: the store
    // still holds the provisional id. So anything the store can already name is older than
    // this attempt and is not ours to take.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "water the plants"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![task_json(500, "water the plants")]),
        )
        .expect(1)
        .mount(&server)
        .await;
    // The create must still happen. Without the store check this mock goes unused and the
    // new task silently becomes id 500.
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(501, "water the plants")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    // The older task, already synced and sitting in the store.
    store
        .upsert_tasks(vec![task(500, "water the plants")])
        .await
        .unwrap();

    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "water the plants")),
        })
        .await
        .unwrap();
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert!(
        store.task(TaskId(501)).await.unwrap().is_some(),
        "the new task was swallowed by the one that was already there"
    );
    assert!(store.task(TaskId(500)).await.unwrap().is_some());
}

/// Queue `count` deletes against a server that accepts every one after `delay`.
async fn queue_deletes(server: &MockServer, store: &Store, count: i64, delay: std::time::Duration) {
    Mock::given(method("DELETE"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"message": "ok"}))
                .set_delay(delay),
        )
        .mount(server)
        .await;
    let tasks: Vec<Task> = (1..=count).map(|id| task(id, "gone")).collect();
    store.upsert_tasks(tasks.clone()).await.unwrap();
    for gone in tasks {
        store
            .queue(Mutation::DeleteTask {
                before: Box::new(gone),
            })
            .await
            .unwrap();
    }
}

fn sending(seen: &[SyncEvent]) -> Vec<usize> {
    seen.iter()
        .filter_map(|event| match event {
            SyncEvent::Sending { remaining } => Some(*remaining),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_long_drain_reports_what_is_left_as_it_goes() {
    // BUG-21: a successfully sent entry emitted nothing, so the status line's queued count
    // sat frozen at 1781 for a 268-second drain while the real queue fell to zero.
    let server = MockServer::start().await;
    let store = Store::in_memory().unwrap();
    queue_deletes(&server, &store, 30, std::time::Duration::from_millis(10)).await;
    let (sync, mut rx) = engine(&server, &store);
    let sync = sync.with_progress_every(std::time::Duration::from_millis(30));

    assert_eq!(sync.push().await.unwrap().sent, 30);

    let seen = sending(&events(&mut rx));
    assert!(
        seen.len() >= 2,
        "a 300 ms drain at a 30 ms interval said nothing on the way: {seen:?}"
    );
    assert!(
        seen.len() < 30,
        "progress was reported per entry rather than throttled: {seen:?}"
    );
    assert!(
        seen.windows(2).all(|pair| pair[0] >= pair[1]),
        "what is left went up during a drain: {seen:?}"
    );
    assert!(seen.iter().all(|left| *left <= 30));
    assert!(
        seen.first().is_some_and(|left| *left > 0),
        "the first report came after the queue had emptied: {seen:?}"
    );
}

#[tokio::test]
async fn a_fast_drain_is_throttled_to_far_fewer_events_than_entries() {
    // The default interval is a quarter second. Forty instant answers finish well inside
    // a handful of those, so per-entry reporting would show here as forty events.
    let server = MockServer::start().await;
    let store = Store::in_memory().unwrap();
    queue_deletes(&server, &store, 40, std::time::Duration::ZERO).await;
    let (sync, mut rx) = engine(&server, &store);

    assert_eq!(sync.push().await.unwrap().sent, 40);

    let seen = sending(&events(&mut rx));
    assert!(
        seen.len() < 10,
        "not throttled: {} events for 40 entries",
        seen.len()
    );
}

#[tokio::test]
async fn a_drain_parses_each_payload_once_however_deep_the_queue() {
    // BUG-23: the drain re-read the whole queue before every entry, parsing every payload
    // each time. 1,781 entries cost 1,586,871 parses; this many cost 1,830 that way.
    let server = MockServer::start().await;
    let store = Store::in_memory().unwrap();
    queue_deletes(&server, &store, 60, std::time::Duration::ZERO).await;
    let (sync, _rx) = engine(&server, &store);

    let before = store.payload_decodes();
    assert_eq!(sync.push().await.unwrap().sent, 60);
    let parsed = store.payload_decodes() - before;

    assert_eq!(
        parsed, 60,
        "a 60-entry drain parsed {parsed} payloads; once each is 60"
    );
}

/// Answers `DELETE`s, holding the first until the test lets it go.
struct HeldFirst {
    arrived: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl wiremock::Respond for HeldFirst {
    fn respond(&self, _request: &wiremock::Request) -> ResponseTemplate {
        // Only the first request has a sender to take; the rest answer at once.
        let first = self.arrived.lock().unwrap().take();
        if let Some(arrived) = first {
            arrived.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
        }
        ResponseTemplate::new(200).set_body_json(json!({"message": "ok"}))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_entry_queued_mid_drain_goes_out_in_the_same_pass() {
    // The drain no longer re-reads the whole queue per entry, so what was queued after it
    // started has to reach it some other way: it asks for ids it has not seen.
    let server = MockServer::start().await;
    let (arrived_tx, arrived) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    Mock::given(method("DELETE"))
        .respond_with(HeldFirst {
            arrived: std::sync::Mutex::new(Some(arrived_tx)),
            release: std::sync::Mutex::new(release_rx),
        })
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    let tasks: Vec<Task> = (1..=3).map(|id| task(id, "gone")).collect();
    store.upsert_tasks(tasks.clone()).await.unwrap();
    for gone in &tasks[..2] {
        store
            .queue(Mutation::DeleteTask {
                before: Box::new(gone.clone()),
            })
            .await
            .unwrap();
    }
    let (sync, _rx) = engine(&server, &store);
    let push = tokio::spawn(async move { sync.push().await.unwrap() });

    // The first request is on the wire, so the pass has read the queue and is mid-drain.
    tokio::task::spawn_blocking(move || arrived.recv().unwrap())
        .await
        .unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(tasks[2].clone()),
        })
        .await
        .unwrap();
    release.send(()).unwrap();

    let report = push.await.unwrap();
    assert_eq!(
        report.sent, 3,
        "the entry queued mid-drain waited for another pass"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

/// Start a push, wait until the server has received a request matching `verb`, then
/// drop the push the way `kill -9` would: nothing after the request is recorded.
async fn kill_mid_request(server: &MockServer, store: &Store, verb: &str) {
    let (engine, _rx) = engine(server, store);
    let sync = Arc::new(engine);
    let running = tokio::spawn({
        let sync = Arc::clone(&sync);
        async move {
            let _ = sync.push().await;
        }
    });
    let mut reached = false;
    for _ in 0..200 {
        let requests = server.received_requests().await.unwrap_or_default();
        if requests.iter().any(|r| r.method.as_str() == verb) {
            reached = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(reached, "the create never reached the server");
    running.abort();
    let _ = running.await;
}

#[tokio::test]
async fn a_task_create_cut_off_mid_request_adopts_on_the_next_push() {
    // BUG-33. The read-before-retry BUG-19 added was gated on a recorded failure, and a
    // process killed mid-request records nothing: the entry came back with `attempts = 0`,
    // skipped the read, and made the task a second time. The request reaching the server
    // is what makes a duplicate possible, so that is what the store must remember.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(task_json(3915, "whiskey"))
                .set_delay(std::time::Duration::from_secs(30)),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();

    kill_mid_request(&server, &store, "PUT").await;

    // The next launch. The server made the task while nobody was listening.
    server.reset().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "whiskey"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![task_json(3915, "whiskey")]),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(3916, "whiskey")))
        .expect(0)
        .mount(&server)
        .await;

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert!(store.task(provisional).await.unwrap().is_none());
    assert!(
        store.task(TaskId(3915)).await.unwrap().is_some(),
        "the retry did not adopt the task the cut-off request made"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_task_create_cut_off_mid_request_still_creates_when_nothing_landed() {
    // The gate must not turn into "never retry": a request the server never acted on
    // leaves nothing to find, and the retry makes the task.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_delay(std::time::Duration::from_secs(30)))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();

    kill_mid_request(&server, &store, "PUT").await;

    server.reset().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "whiskey"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(Vec::<serde_json::Value>::new()),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(77, "whiskey")))
        .expect(1)
        .mount(&server)
        .await;

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 1);
    assert!(store.task(TaskId(77)).await.unwrap().is_some());
}

#[tokio::test]
async fn a_first_task_create_does_not_read_before_it_writes() {
    // The cost side of the BUG-33 fix: the mark is set before the request, but it is the
    // *stored* mark from an earlier attempt that arms the read, so a first attempt still
    // goes straight to the create.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .respond_with(ResponseTemplate::new(200).set_body_json(Vec::<serde_json::Value>::new()))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(77, "whiskey")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
}

#[tokio::test]
async fn a_label_create_cut_off_mid_request_adopts_on_the_next_push() {
    // BUG-33's label half: the same gate, the same gap.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"id": 41, "title": "next"}))
                .set_delay(std::time::Duration::from_secs(30)),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();

    kill_mid_request(&server, &store, "PUT").await;

    server.reset().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels")))
        .and(query_param("s", "next"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![json!({"id": 41, "title": "next"})]),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 42, "title": "next"})))
        .expect(0)
        .mount(&server)
        .await;

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    let labels = store
        .labels(LabelFilter::default(), LabelSort::default())
        .await
        .unwrap();
    assert_eq!(labels.len(), 1, "one label, not two; saw {labels:?}");
    assert_eq!(labels[0].id, LabelId(41));
}

#[tokio::test]
async fn a_refused_search_does_not_reject_the_create_it_guards() {
    // The read before a retry exists to stop a duplicate. A 4xx on that read is the
    // server's final word about the *search*, not about the create, and treating it as
    // the create's answer rolled the user's task back. Create instead: a duplicate is
    // visible and deletable, a lost task is neither.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"code": 0, "message": "bad search"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(77, "whiskey")))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    assert!(store.task(TaskId(77)).await.unwrap().is_some());
}

#[tokio::test]
async fn a_refused_search_does_not_reject_the_label_create_it_guards() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels")))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"code": 0, "message": "bad search"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 41, "title": "next"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .defer(
            created.id,
            "connection reset".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    let labels = store
        .labels(LabelFilter::default(), LabelSort::default())
        .await
        .unwrap();
    assert_eq!(labels.len(), 1, "{labels:?}");
    assert_eq!(labels[0].id, LabelId(41));
}

#[tokio::test]
async fn a_retry_adopts_its_own_task_even_after_a_pull_has_stored_it() {
    // Found by the 2026-11-10 review. The paused-server case BUG-19 was found by: the create
    // times out, the server makes the task anyway, and the same pass's pull stores it. The
    // retry's search then finds a task the store already knows, and "the store knows it" was
    // read as "it is somebody else's", so a second task was made. A task created on the
    // server after this create was queued, with nothing of its own queued here, is ours.
    let server = MockServer::start().await;
    let mut ours = task_json(3915, "whiskey");
    ours["created"] = json!(jiff::Timestamp::now().to_string());
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("s", "whiskey"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-pagination-total-pages", "1")
                .set_body_json(vec![ours.clone()]),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(3916, "whiskey")))
        .expect(0)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "whiskey")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    store
        .defer(
            created.id,
            "timed out".into(),
            Some(std::time::Duration::ZERO),
        )
        .await
        .unwrap();
    // What the pull in the same pass did with the task the timed-out request made.
    let mut pulled = task(3915, "whiskey");
    pulled.created = Some(jiff::Timestamp::now()).into();
    store.upsert_tasks_from_server(vec![pulled]).await.unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
    assert!(store.task(provisional).await.unwrap().is_none());
    assert!(store.task(TaskId(3915)).await.unwrap().is_some());
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

/// Label 7 on the server and in the store, task 5 without it, a rename of 7 queued and
/// then an attach of 7 to task 5. What the rename's answer does to the attach is what
/// the two tests below ask.
async fn rename_then_attach(store: &Store) {
    store
        .upsert_labels(vec![label(7, "errands")])
        .await
        .unwrap();
    store.upsert_tasks(vec![task(5, "post")]).await.unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(7, "errands")),
            after: Box::new(label(7, "chores")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(5),
            label: Box::new(label(7, "chores")),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_rejected_label_rename_does_not_take_the_attaches_of_that_label() {
    // `references` widens a rejection only because an attach built on a refused
    // `CreateLabel` names an id no server issued. Label 7 is real; refusing its new title
    // says nothing about attaching it, and discarding the attach took it off task 5.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/7")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": 7, "title": "errands"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/labels/7")))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"code": 4001, "message": "invalid"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/5/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": 7})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    rename_then_attach(&store).await;

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1, "only the rename was refused");
    assert_eq!(report.sent, 1, "the attach went out");
    let labels = store.task(TaskId(5)).await.unwrap().unwrap().labels;
    assert_eq!(
        labels.iter().map(|l| l.id).collect::<Vec<_>>(),
        vec![LabelId(7)],
        "the attach was rolled back with a rename it did not depend on"
    );
}

#[tokio::test]
async fn a_failing_label_rename_does_not_hold_back_the_attaches_of_that_label() {
    // Blocking by `references` exists for the id a deferred `CreateLabel` has yet to
    // define. A real label's rename failing leaves the id exactly as valid as it was.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/labels/7")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/5/labels")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"label_id": 7})))
        .expect(2)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    rename_then_attach(&store).await;

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();
    assert_eq!(report.sent, 1, "the attach was held back by the rename");
    assert_eq!(report.deferred, 1, "the rename, and nothing else");

    // And while the rename waits out its backoff, which blocks by a different branch.
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(5),
            label: Box::new(label(7, "chores")),
        })
        .await
        .unwrap();
    let second = sync.push().await.unwrap();
    assert_eq!(
        second.sent, 1,
        "the attach was held back by a rename in its backoff"
    );
}

#[tokio::test]
async fn an_entry_held_back_by_its_label_still_holds_back_its_task() {
    // The attach waits for the label it names, but its subject is task 5, and a later
    // entry for task 5 was free to overtake it. The delete went out first, and the
    // attach then followed it to a task the server no longer has.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/labels")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/5")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"message": "ok"})))
        .expect(0)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(5, "post")]).await.unwrap();
    store
        .queue(Mutation::CreateLabel {
            label: Box::new(label(0, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::AttachLabel {
            task: TaskId(5),
            label: Box::new(label(-1, "next")),
        })
        .await
        .unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(task(5, "post")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();
    assert_eq!(
        report.sent, 0,
        "the delete overtook the attach queued before it"
    );
    assert_eq!(report.deferred, 3);

    // And on the next pass, with the create inside its backoff.
    let second = sync.push().await.unwrap();
    assert_eq!(
        second.sent, 0,
        "the delete overtook the attach on the next pass"
    );
}

#[tokio::test]
async fn a_task_deleted_before_its_create_was_sent_does_not_come_back() {
    // Created and deleted offline, then the network returns. The create lands as 100,
    // the settle wrote the server's row 100, and the delete then succeeded on the server
    // and left that row on screen until the next full pull: a ghost of a task the user
    // deleted and the server no longer has.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(100, "typo")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/100")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"message": "ok"})))
        .expect(1)
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "typo")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(task(provisional.get(), "typo")),
        })
        .await
        .unwrap();
    assert!(store.task(provisional).await.unwrap().is_none());

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.sent, 2);
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert!(
        store.task(TaskId(100)).await.unwrap().is_none(),
        "the deleted task came back under the id the server gave it"
    );
}

#[tokio::test]
async fn a_task_deleted_before_its_create_comes_back_if_the_delete_is_refused() {
    // The other half: skipping the server's row must not lose the task when the delete
    // is rolled back. The rollback restores `before`, retargeted to the real id.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(100, "keep")))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{API}/tasks/100")))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({"code": 4001, "message": "no"})),
        )
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "keep")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(task(provisional.get(), "keep")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!(report.rejected, 1);
    assert_eq!(
        store.task(TaskId(100)).await.unwrap().map(|t| t.title),
        Some("keep".to_string()),
        "a refused delete must put the task back"
    );
}

#[tokio::test]
async fn an_edit_queued_behind_a_create_stays_on_screen_when_the_create_settles() {
    // The create's answer is the task as it was created, before the rename queued behind
    // it. Writing that answer over the local row showed the old title until the rename
    // was sent -- and here the rename is deferred, so it stayed until the next pass.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(100, "buy milk")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks/100")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"message": "busy"})))
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "buy milk")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(provisional.get(), "buy milk")),
            after: Box::new(task(provisional.get(), "buy oat milk")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.deferred, 1);

    let shown = store.task(TaskId(100)).await.unwrap().expect("the task");
    assert_eq!(
        shown.title, "buy oat milk",
        "the settle put the server's pre-edit copy over a queued edit"
    );
    assert!(store.task(provisional).await.unwrap().is_none());
}

#[tokio::test]
async fn a_pull_does_not_overwrite_a_label_rename_that_has_not_been_sent() {
    // A task with a queued change is skipped by a pull; a label was not. Label 7 reaches
    // the store twice in one pull -- in the labels listing and embedded in task 1 -- and
    // either write put the server's old title back over the rename on screen.
    let server = MockServer::start().await;
    let mut carrying = task_json(1, "errand");
    carrying["labels"] = json!([{"id": 7, "title": "errands"}]);
    mount_pull(&server, vec![carrying]).await;

    let store = Store::in_memory().unwrap();
    store
        .upsert_labels(vec![label(7, "errands")])
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateLabel {
            before: Box::new(label(7, "errands")),
            after: Box::new(label(7, "chores")),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.pull().await.unwrap();

    assert_eq!(
        store
            .label(LabelId(7))
            .await
            .unwrap()
            .expect("label 7")
            .title,
        "chores",
        "a pull put the server's title back over a queued rename"
    );
    let labels = store.task(TaskId(1)).await.unwrap().unwrap().labels;
    assert_eq!(
        labels.iter().map(|l| l.id).collect::<Vec<_>>(),
        vec![LabelId(7)],
        "the task still carries the label, whatever its row says"
    );
}

/// Refuses every request with a `400`, holding the first until the test lets it go.
struct HeldRefusal {
    arrived: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl wiremock::Respond for HeldRefusal {
    fn respond(&self, _request: &wiremock::Request) -> ResponseTemplate {
        let first = self.arrived.lock().unwrap().take();
        if let Some(arrived) = first {
            arrived.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
        }
        ResponseTemplate::new(400).set_body_json(json!({"code": 4001, "message": "invalid"}))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_queued_mid_pass_goes_with_its_rejected_create() {
    // The rejection discarded only what the pass had already seen. An edit made while
    // the create was on the wire survived it, went out as `GET /tasks/-1`, and its own
    // rollback put back a task that never existed anywhere.
    let server = MockServer::start().await;
    let (arrived_tx, arrived) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(HeldRefusal {
            arrived: std::sync::Mutex::new(Some(arrived_tx)),
            release: std::sync::Mutex::new(release_rx),
        })
        .mount(&server)
        .await;

    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "too long")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().task().unwrap();
    let (sync, _rx) = engine(&server, &store);
    let push = tokio::spawn(async move { sync.push().await.unwrap() });

    tokio::task::spawn_blocking(move || arrived.recv().unwrap())
        .await
        .unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(provisional.get(), "too long")),
            after: Box::new(task(provisional.get(), "still too long")),
        })
        .await
        .unwrap();
    release.send(()).unwrap();

    let report = push.await.unwrap();
    assert_eq!(
        report.rejected, 2,
        "the edit outlived the create it was built on"
    );
    assert_eq!(store.pending_count().await.unwrap(), 0);
    assert!(
        store.task(provisional).await.unwrap().is_none(),
        "a task the server refused to create is back on screen"
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "something was sent for a provisional id");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_processes_pushing_one_store_send_a_create_once() {
    // BUG-36. Two `Store` handles on one file stand in for two processes: the lock
    // belongs to the open file, so two handles exclude each other as two processes do.
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(task_json(41, "once"))
                // Long enough that the second push starts while the first is waiting.
                .set_delay(std::time::Duration::from_millis(400)),
        )
        .expect(1)
        .mount(&server)
        .await;
    let dir = std::env::temp_dir().join(format!("tui-do-push-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = Store::open(dir.join("tui-do.db")).await.unwrap();
    a.upsert_projects(vec![Project {
        id: ProjectId(1),
        title: "Work".to_string(),
        ..Project::default()
    }])
    .await
    .unwrap();
    a.queue(Mutation::CreateTask {
        task: Box::new(task(0, "once")),
    })
    .await
    .unwrap();
    let b = Store::open(dir.join("tui-do.db")).await.unwrap();

    let (first, _rx) = engine(&server, &a);
    let (second, _rx) = engine(&server, &b);
    let (one, two) = tokio::join!(first.push(), second.push());
    let (one, two) = (one.unwrap(), two.unwrap());

    assert_eq!(one.sent + two.sent, 1);
    assert!(one.is_complete() && two.is_complete());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_failed_entry_is_due_once_its_backoff_ends() {
    // BUG-38: what the interface's timer asks before it retries unprompted.
    let store = Store::in_memory().unwrap();
    store
        .upsert_projects(vec![Project {
            id: ProjectId(1),
            title: "Work".to_string(),
            ..Project::default()
        }])
        .await
        .unwrap();
    let entry = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "later")),
        })
        .await
        .unwrap();
    let now = jiff::Timestamp::now();
    assert!(!store.retry_is_due(now).await.unwrap(), "never tried");
    store
        .defer(entry.id, "down".to_string(), None)
        .await
        .unwrap();
    assert!(
        !store.retry_is_due(now).await.unwrap(),
        "inside its backoff"
    );
    let later = now + jiff::SignedDuration::from_secs(10);
    assert!(store.retry_is_due(later).await.unwrap());
}

/// A comment as the server sends it, by the user `mount_pull` signs in as.
fn comment_json(id: i64, text: &str, created: &str) -> serde_json::Value {
    json!({
        "id": id,
        "comment": text,
        "author": {"id": 1, "username": "swasko"},
        "created": created,
        "updated": created
    })
}

fn add_comment(task: i64, text: &str) -> Mutation {
    Mutation::AddComment {
        task: TaskId(task),
        comment: Box::new(TaskComment {
            comment: text.to_string(),
            ..TaskComment::default()
        }),
    }
}

async fn texts(store: &Store, task: i64) -> Vec<String> {
    let task = store.task(TaskId(task)).await.unwrap().unwrap();
    task.comments.into_iter().map(|c| c.comment).collect()
}

async fn mount_user(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("{API}/user")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": 1, "username": "swasko"})),
        )
        .mount(server)
        .await;
}

/// Answer `GET /tasks/{task}/comments` with one page of these.
async fn mount_thread(server: &MockServer, task: i64, comments: Vec<serde_json::Value>) {
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks/{task}/comments")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(comments)
                .append_header("x-pagination-total-pages", "1"),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_pull_stores_comments_oldest_first() {
    // Vikunja 2.8 lists them in no particular order.
    let server = MockServer::start().await;
    let mut commented = task_json(1, "talked about");
    commented["comment_count"] = json!(2);
    commented["comments"] = json!([
        comment_json(6, "second", "2026-08-02T10:00:00Z"),
        comment_json(5, "first", "2026-08-01T10:00:00Z"),
    ]);
    mount_pull(&server, vec![commented]).await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    sync.pull().await.unwrap();

    assert_eq!(texts(&store, 1).await, ["first", "second"]);
    let asked = server.received_requests().await.unwrap();
    assert!(
        asked
            .iter()
            .any(|r| r.url.query().is_some_and(
                |q| q.contains("expand=comments") && q.contains("expand=comment_count")
            )),
        "the listing has to be asked for them"
    );
    assert!(
        !asked.iter().any(|r| r.url.path().ends_with("/comments")),
        "a complete thread needs no second request"
    );
}

#[tokio::test]
async fn a_thread_the_listing_cut_short_is_fetched_whole() {
    let server = MockServer::start().await;
    let mut commented = task_json(1, "talked about");
    commented["comment_count"] = json!(2);
    commented["comments"] = json!([comment_json(5, "first", "2026-08-01T10:00:00Z")]);
    mount_pull(&server, vec![commented]).await;
    mount_thread(
        &server,
        1,
        vec![
            comment_json(5, "first", "2026-08-01T10:00:00Z"),
            comment_json(6, "newest", "2026-08-02T10:00:00Z"),
        ],
    )
    .await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    sync.pull().await.unwrap();

    assert_eq!(texts(&store, 1).await, ["first", "newest"]);
}

#[tokio::test]
async fn a_token_that_cannot_read_a_long_thread_still_syncs() {
    let server = MockServer::start().await;
    let mut commented = task_json(1, "talked about");
    commented["comment_count"] = json!(2);
    commented["comments"] = json!([comment_json(5, "first", "2026-08-01T10:00:00Z")]);
    mount_pull(&server, vec![commented, task_json(2, "after it")]).await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    assert_eq!(sync.pull().await.unwrap().tasks, 2);
    assert_eq!(texts(&store, 1).await, ["first"]);
}

#[tokio::test]
async fn a_server_that_does_not_say_leaves_stored_comments_alone() {
    // Vikunja 1.0 and 2.0 accept the question and answer without comments or a count.
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "talked about")]).await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(
            9,
            "mine",
            "2026-08-02T10:00:00Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store
        .upsert_tasks(vec![task(1, "talked about")])
        .await
        .unwrap();
    store.queue(add_comment(1, "mine")).await.unwrap();
    let (sync, _rx) = engine(&server, &store);

    sync.once().await.unwrap();

    assert_eq!(texts(&store, 1).await, ["mine"]);
}

#[tokio::test]
async fn a_comment_shows_at_once_and_settles_as_the_servers_copy() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/comments")))
        .and(body_partial_json(json!({"comment": "hello"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(
            9,
            "hello",
            "2026-08-02T10:00:00Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    store.queue(add_comment(1, "hello")).await.unwrap();
    let typed = store.task(TaskId(1)).await.unwrap().unwrap().comments;
    assert!(
        typed[0].id.get() < 0,
        "provisional until the server answers"
    );

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);

    let settled = store.task(TaskId(1)).await.unwrap().unwrap().comments;
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].id.get(), 9);
    assert_eq!(settled[0].author.as_ref().unwrap().username, "swasko");
    assert_eq!(store.pending_count().await.unwrap(), 0);
}

#[tokio::test]
async fn a_comment_on_a_task_the_server_has_not_seen_follows_it() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/projects/1/tasks")))
        .respond_with(ResponseTemplate::new(201).set_body_json(task_json(50, "new")))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/50/comments")))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(
            9,
            "hello",
            "2026-08-02T10:00:00Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    let created = store
        .queue(Mutation::CreateTask {
            task: Box::new(task(0, "new")),
        })
        .await
        .unwrap();
    let provisional = created.mutation.subject().id();
    store
        .queue(add_comment(provisional, "hello"))
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 2);

    assert_eq!(texts(&store, 50).await, ["hello"]);
}

#[tokio::test]
async fn a_retried_comment_adopts_the_one_the_lost_response_made() {
    let server = MockServer::start().await;
    mount_user(&server).await;
    let now = jiff::Timestamp::now().to_string();
    mount_thread(&server, 1, vec![comment_json(9, "hello", &now)]).await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(201))
        .expect(0)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    let queued = store.queue(add_comment(1, "hello")).await.unwrap();
    // Sent, and the process died before the answer was stored.
    store.mark_sent(queued.id).await.unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);

    let settled = store.task(TaskId(1)).await.unwrap().unwrap().comments;
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].id.get(), 9);
}

#[tokio::test]
async fn a_retried_comment_does_not_adopt_an_older_or_someone_elses() {
    let server = MockServer::start().await;
    mount_user(&server).await;
    let now = jiff::Timestamp::now().to_string();
    let mut theirs = comment_json(8, "+1", &now);
    theirs["author"] = json!({"id": 2, "username": "alice"});
    mount_thread(
        &server,
        1,
        vec![comment_json(7, "+1", "2026-08-01T10:00:00Z"), theirs],
    )
    .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(9, "+1", &now)))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    let queued = store.queue(add_comment(1, "+1")).await.unwrap();
    store.mark_sent(queued.id).await.unwrap();

    let (sync, _rx) = engine(&server, &store);
    assert_eq!(sync.push().await.unwrap().sent, 1);
}

#[tokio::test]
async fn a_token_without_the_comment_permission_refuses_only_the_comment() {
    // Vikunja answers 401 for this, which for a dead token is worth waiting out. Waiting
    // here would hold the edit queued behind it for good.
    let server = MockServer::start().await;
    mount_user(&server).await;
    mount_task_read(&server, 1, "a").await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(task_json(1, "renamed")))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    store.queue(add_comment(1, "hello")).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "a")),
            after: Box::new(task(1, "renamed")),
        })
        .await
        .unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!((report.sent, report.rejected, report.deferred), (1, 1, 0));
    assert!(texts(&store, 1).await.is_empty());
    assert!(events(&mut rx).iter().any(|event| matches!(
        event,
        SyncEvent::Rejected { kind, message, .. }
            if kind == "add_comment" && message.contains("tasks_comments")
    )));
}

#[tokio::test]
async fn a_retried_comment_the_token_may_not_read_is_refused_too() {
    // The search before a retry met the 401 first, and waiting that out held back every
    // later change to the task.
    let server = MockServer::start().await;
    mount_user(&server).await;
    Mock::given(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    let queued = store.queue(add_comment(1, "hello")).await.unwrap();
    store.mark_sent(queued.id).await.unwrap();

    let (sync, mut rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!((report.rejected, report.deferred), (1, 0));
    assert!(events(&mut rx).iter().any(|event| matches!(
        event,
        SyncEvent::CommentRefused { task: TaskId(1), comment } if comment.contains("hello")
    )));
}

#[tokio::test]
async fn a_comment_waits_when_the_token_itself_is_dead() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    store.queue(add_comment(1, "hello")).await.unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!((report.rejected, report.deferred), (0, 1));
    assert_eq!(texts(&store, 1).await, ["hello"]);
}

#[tokio::test]
async fn a_refused_edit_does_not_take_a_comment_with_it() {
    let server = MockServer::start().await;
    mount_task_read(&server, 1, "a").await;
    Mock::given(method("POST"))
        .and(path(format!("{API}/tasks/1")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{API}/tasks/1/comments")))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(
            9,
            "hello",
            "2026-08-02T10:00:00Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    store
        .queue(Mutation::UpdateTask {
            before: Box::new(task(1, "a")),
            after: Box::new(task(1, "")),
        })
        .await
        .unwrap();
    store.queue(add_comment(1, "hello")).await.unwrap();

    let (sync, _rx) = engine(&server, &store);
    let report = sync.push().await.unwrap();

    assert_eq!((report.sent, report.rejected), (1, 1));
    assert_eq!(texts(&store, 1).await, ["hello"]);
}

#[tokio::test]
async fn a_refused_delete_puts_the_comments_back() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    store.upsert_tasks(vec![task(1, "a")]).await.unwrap();
    let commented = store.queue(add_comment(1, "hello")).await.unwrap();
    store.complete(commented.id).await.unwrap();
    let before = store.task(TaskId(1)).await.unwrap().unwrap();
    store
        .queue(Mutation::DeleteTask {
            before: Box::new(before),
        })
        .await
        .unwrap();

    let (sync, _rx) = engine(&server, &store);
    sync.push().await.unwrap();

    assert_eq!(texts(&store, 1).await, ["hello"]);
}

#[tokio::test]
async fn a_token_without_the_comment_permission_still_pulls_tasks() {
    // Measured on Vikunja 2.8.0: 401 for the whole listing, not for the comments alone.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{API}/tasks")))
        .and(query_param("expand", "comments"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    mount_pull(&server, vec![task_json(1, "a"), task_json(2, "b")]).await;
    let store = Store::in_memory().unwrap();
    let (sync, _rx) = engine(&server, &store);

    assert_eq!(sync.pull().await.unwrap().tasks, 2);
    let told = store.task(TaskId(1)).await.unwrap().unwrap().comment_count;
    assert_eq!(told, None, "not told is not the same as none");
}

#[tokio::test]
async fn a_task_deleted_elsewhere_is_named_by_the_full_pull_that_removes_it() {
    let server = MockServer::start().await;
    mount_pull(&server, vec![task_json(1, "kept")]).await;
    let store = Store::in_memory().unwrap();
    let gone = serde_json::from_value(task_json(2, "gone")).unwrap();
    store.upsert_tasks(vec![gone]).await.unwrap();
    let (sync, mut rx) = engine(&server, &store);

    for expected in [vec![vec!["gone".to_string()]], Vec::new()] {
        sync.pull().await.unwrap();
        let named: Vec<Vec<String>> = events(&mut rx)
            .into_iter()
            .filter_map(|event| match event {
                SyncEvent::Vanished { titles } => Some(titles),
                _ => None,
            })
            .collect();
        assert_eq!(named, expected);
    }
}
