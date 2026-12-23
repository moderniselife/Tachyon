//! The AI course assistant against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped with a
//! note when unset) and a fake model server: details, sections, groupings, auto-apply above the
//! match assistant's threshold, the Review queue (accept, reject, undo), and that nothing the AI
//! says can break a course (made-up ids, a section start that does not exist).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_ai::{AiService, FileConfig};
use tachyon_api::admin::AdminHooks;
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_ingest::{FileEvent, Ingester};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        false
    }
}

/// The server's way of reading course folders again, with the real ingester.
struct Admin(Arc<Ingester>);

#[async_trait::async_trait]
impl AdminHooks for Admin {
    async fn rebuild_courses(&self, folders: &[(SourceId, String)]) {
        for (s, f) in folders {
            self.0
                .rebuild_course_folders(*s, std::slice::from_ref(f))
                .await
                .unwrap();
        }
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    _dir: tempfile::TempDir,
}

type Handler = Arc<dyn Fn(&str, &Value) -> String + Send + Sync>;

async fn chat(State(h): State<Handler>, body: axum::body::Bytes) -> axum::Json<Value> {
    let v: Value = serde_json::from_slice(&body).unwrap();
    let system = v["messages"][0]["content"].as_str().unwrap_or("");
    let user: Value = serde_json::from_str(
        v["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap()
            .split("\n\nYour previous answer")
            .next()
            .unwrap(),
    )
    .unwrap_or(Value::Null);
    axum::Json(
        json!({"choices": [{"message": {"content": h(system, &user)}}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}}),
    )
}

async fn fake_ai(h: impl Fn(&str, &Value) -> String + Send + Sync + 'static) -> String {
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .with_state(Arc::new(h) as Handler);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

impl T {
    async fn new() -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = match PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: {e}");
                return None;
            }
        };
        let name = format!(
            "tachyon_courseai_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let ai = AiService::new(
            cat.pool().clone(),
            dir.path().join("ai"),
            FileConfig::default(),
        );
        let ingest = Arc::new(Ingester::new(cat.clone()));
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_ai(ai.clone())
        .with_admin(Arc::new(Admin(ingest)));
        let app = Router::new().nest("/api/v1", router(state));
        let mut t = Self {
            app,
            cat,
            admin,
            name,
            token: String::new(),
            _dir: dir,
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        t.token = v["token"].as_str().unwrap().to_owned();
        Some(t)
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let s = res.status();
        let b = res.into_body().collect().await.unwrap().to_bytes();
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(method, path, body).await;
        assert!(s.is_success(), "{method} {path}: {s} {v}");
        v
    }

    async fn course_by_folder(&self, folder: &str) -> Option<i64> {
        sqlx::query_scalar("SELECT title_id FROM course_info WHERE folder = $1")
            .bind(folder)
            .fetch_optional(self.cat.pool())
            .await
            .unwrap()
    }

    async fn detail(&self, id: i64) -> Value {
        self.ok("GET", &format!("/courses/{id}"), None).await
    }
}

fn lesson_titles(d: &Value) -> Vec<String> {
    d["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["lessons"].as_array().unwrap().iter())
        .map(|l| l["title"].as_str().unwrap().to_owned())
        .collect()
}

fn lesson_ids(d: &Value) -> Vec<String> {
    d["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["lessons"].as_array().unwrap().iter())
        .map(|l| l["id"].as_str().unwrap().to_owned())
        .collect()
}

const PY: &str = "edu/Udemy - Python Bootcamp [FreeCourseSite.com]";
const DS: &str = "edu/Data Structures";
const EX: &str = "edu/Data Structures Extra";

/// What the fake model says, by what it was asked.
fn model(system: &str, user: &Value) -> String {
    if system.contains("tidy the details") {
        let folder = user["folder"].as_str().unwrap_or("");
        return if folder.contains("Python") {
            json!({"title": "Python Bootcamp", "instructor": null, "description": "Learn Python from scratch.", "category": "programming", "confidence": 0.95, "explanation": "clear"})
        } else if folder == "Data Structures" {
            json!({"title": "Data Structures and Algorithms", "instructor": "Someone", "description": "Lists, trees and graphs.", "category": "Programming", "confidence": 0.6, "explanation": "not sure"})
        } else {
            json!({"title": "Data Structures Extras", "instructor": null, "description": "", "category": "Not a real category", "confidence": 0.9, "explanation": "extra lessons"})
        }
        .to_string();
    }
    if system.contains("into sections") {
        let n = user["lessons"].as_array().unwrap().len();
        let course = user["course"].as_str().unwrap_or("");
        return if course.contains("Python") {
            json!({"sections": [{"title": "Basics", "start": 1}, {"title": "Advanced", "start": 8}], "confidence": 0.9, "explanation": "topics"})
        } else if n == 12 {
            // a start that does not exist: rejected, asked again, then given up on
            json!({"sections": [{"title": "All", "start": 1}, {"title": "Ghost", "start": 99}], "confidence": 0.99})
        } else {
            json!({"sections": [{"title": "One", "start": 1}], "confidence": 0.0})
        }
        .to_string();
    }
    // the groupings
    let courses = user["courses"].as_array().unwrap();
    let id_of = |f: &str| {
        courses
            .iter()
            .find(|c| c["folder"] == f)
            .map(|c| c["id"].as_i64().unwrap())
    };
    match (id_of("Data Structures"), id_of("Data Structures Extra")) {
        (Some(ds), Some(ex)) => json!({"merge": [], "strays": [
            {"course": ex, "into": ds, "confidence": 0.6, "explanation": "the extras are lessons of the course"},
            {"course": 424242, "into": ds, "confidence": 0.99, "explanation": "made up"}]}),
        _ => json!({"merge": [], "strays": []}),
    }
    .to_string()
}

#[tokio::test]
async fn the_assistant_suggests_applies_the_sure_ones_and_queues_the_rest() {
    let Some(t) = T::new().await else { return };
    t.cat
        .upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
    t.cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let ingest = Ingester::new(t.cat.clone());
    ingest.refresh_libraries().await.unwrap();
    let topics = [
        "Variables",
        "Loops",
        "Functions",
        "Classes",
        "Files",
        "Errors",
        "Modules",
        "Decorators",
        "Generators",
        "Async",
        "Testing",
        "Packaging",
        "Deploying",
        "Wrap up",
    ];
    let mut ev = Vec::new();
    for (i, topic) in topics.iter().enumerate() {
        ev.push(FileEvent::added(
            "disk",
            format!("{PY}/{:02} {topic}.mp4", i + 1),
            Some(1000),
        ));
    }
    for i in 1..=12 {
        ev.push(FileEvent::added(
            "disk",
            format!("{DS}/{i:02} Lecture {i}.mp4"),
            Some(1000),
        ));
    }
    ev.push(FileEvent::added(
        "disk",
        format!("{EX}/01 Bonus Heaps.mp4"),
        Some(1000),
    ));
    ev.push(FileEvent::added(
        "disk",
        format!("{EX}/02 Bonus Tries.mp4"),
        Some(1000),
    ));
    ingest.ingest_events(ev).await.unwrap();
    let py = t.course_by_folder(PY).await.unwrap();
    let ds = t.course_by_folder(DS).await.unwrap();
    let ex = t.course_by_folder(EX).await.unwrap();
    let py_lessons_before = lesson_ids(&t.detail(py).await);
    assert_eq!(py_lessons_before.len(), 14);

    // nothing happens until AI is set up
    let (s, _) = t
        .call("POST", "/admin/courses/review/scan", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);

    let base = fake_ai(model).await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "test-model", "apiKey": "sk-x"}, "features": {"organise": true}, "retries": 0})),
    )
    .await;
    let sum = t
        .ok("POST", "/admin/courses/review/scan", Some(json!({})))
        .await;
    assert_eq!(sum["failed"], 1, "the made-up start is given up on: {sum}");
    // applied: Python details (0.95), Python sections (0.9), Extras details (0.9)
    assert_eq!(sum["autoApplied"], 3, "{sum}");

    // Python: the AI's title and category, two sections, and every lesson is the same title as before
    let d = t.detail(py).await;
    assert_eq!(d["title"], "Python Bootcamp");
    assert_eq!(d["category"], "Programming");
    assert_eq!(d["description"], "Learn Python from scratch.");
    let secs = d["sections"].as_array().unwrap();
    assert_eq!(
        secs.iter()
            .map(|s| s["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Basics", "Advanced"]
    );
    assert_eq!(secs[0]["lessons"].as_array().unwrap().len(), 7);
    let mut after = lesson_ids(&d);
    let mut before = py_lessons_before.clone();
    after.sort();
    before.sort();
    assert_eq!(
        after, before,
        "re-sectioning keeps each lesson (and its progress)"
    );
    // a bad category falls back to Other, and a title the model is not sure of waits
    assert_eq!(t.detail(ex).await["category"], "Other");
    assert_eq!(t.detail(ds).await["title"], "Data Structures");

    // a rescan does not undo the AI's work
    let rescan = Ingester::new(t.cat.clone());
    rescan.refresh_libraries().await.unwrap();
    rescan
        .ingest_events(vec![FileEvent::added(
            "disk",
            format!("{PY}/15 Bonus.mp4"),
            Some(1000),
        )])
        .await
        .unwrap();
    let d = t.detail(py).await;
    assert_eq!(d["title"], "Python Bootcamp");
    assert_eq!(d["sections"].as_array().unwrap().len(), 2);
    assert_eq!(lesson_ids(&d).len(), 15);

    // the queue: DS details, DS sections were rejected (bad start), the stray waits
    let q = t
        .ok("GET", "/admin/courses/review?status=pending", None)
        .await;
    let items = q["items"].as_array().unwrap();
    let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["stray", "details"], "most sure first: {q}");
    assert_eq!(q["counts"]["pending"], 2);
    assert_eq!(q["counts"]["accepted"], 3);
    assert_eq!(
        items[1]["proposal"]["title"],
        "Data Structures and Algorithms"
    );
    assert_eq!(items[1]["course"]["title"], "Data Structures");

    // accept the details: a name, an instructor, a category
    let details = items[1]["id"].as_i64().unwrap();
    t.ok(
        "POST",
        &format!("/admin/courses/review/{details}/accept"),
        None,
    )
    .await;
    let d = t.detail(ds).await;
    assert_eq!(
        (d["title"].as_str(), d["instructor"].as_str()),
        (Some("Data Structures and Algorithms"), Some("Someone"))
    );
    // and undo puts the old ones back
    t.ok(
        "POST",
        &format!("/admin/courses/review/{details}/undo"),
        None,
    )
    .await;
    let d = t.detail(ds).await;
    assert_eq!(d["title"], "Data Structures");
    assert!(d["instructor"].is_null());
    let (s, _) = t
        .call(
            "POST",
            &format!("/admin/courses/review/{details}/undo"),
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "only an accepted suggestion can be undone"
    );

    // accept the grouping: the extras become lessons of Data Structures, their own course goes
    let stray = items[0]["id"].as_i64().unwrap();
    t.ok(
        "POST",
        &format!("/admin/courses/review/{stray}/accept"),
        None,
    )
    .await;
    let d = t.detail(ds).await;
    assert_eq!(lesson_ids(&d).len(), 14);
    assert!(lesson_titles(&d).contains(&"Bonus Heaps".to_owned()));
    let gone: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE id = $1")
        .bind(ex)
        .fetch_optional(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(gone, None, "the emptied course is removed");
    // the files are still playable titles
    let owner: Option<i64> = sqlx::query_scalar("SELECT title_id FROM files WHERE path = $1")
        .bind(format!("{EX}/01 Bonus Heaps.mp4"))
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert!(owner.is_some());
    // a rescan keeps the moved lessons where they were put; a new file in that folder is its own course until the AI places it too
    rescan
        .ingest_events(vec![FileEvent::added(
            "disk",
            format!("{EX}/03 Bonus Graphs.mp4"),
            Some(1000),
        )])
        .await
        .unwrap();
    assert_eq!(lesson_ids(&t.detail(ds).await).len(), 14);
    assert!(t.course_by_folder(EX).await.is_some());

    // undo: the extras are their own course again
    t.ok("POST", &format!("/admin/courses/review/{stray}/undo"), None)
        .await;
    let d = t.detail(ds).await;
    assert_eq!(lesson_ids(&d).len(), 12);
    let ex2 = t
        .course_by_folder(EX)
        .await
        .expect("the extras are a course again");
    assert_eq!(lesson_ids(&t.detail(ex2).await).len(), 3);

    // reject does nothing but close it
    let items = t.ok("GET", "/admin/courses/review?status=all", None).await;
    assert!(items["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["status"] != "pending"));
    t.finish().await;
}

#[tokio::test]
async fn sections_the_model_is_not_sure_of_wait_and_can_be_rejected() {
    let Some(t) = T::new().await else { return };
    t.cat
        .upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
    t.cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let ingest = Ingester::new(t.cat.clone());
    ingest.refresh_libraries().await.unwrap();
    let ev: Vec<FileEvent> = (1..=13)
        .map(|i| {
            FileEvent::added(
                "disk",
                format!("edu/Python Course/{i:02} Part {i}.mp4"),
                Some(10),
            )
        })
        .collect();
    ingest.ingest_events(ev).await.unwrap();
    let base = fake_ai(|system, _| {
        if system.contains("tidy the details") {
            json!({"title": "Python", "category": "Programming", "confidence": 0.3, "explanation": "?"}).to_string()
        } else if system.contains("into sections") {
            json!({"sections": [{"title": "A", "start": 1}, {"title": "B", "start": 7}], "confidence": 0.5, "explanation": "maybe"}).to_string()
        } else {
            json!({"merge": [], "strays": []}).to_string()
        }
    })
    .await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "sk-x"}, "features": {"organise": true}, "retries": 0})),
    )
    .await;
    let sum = t
        .ok("POST", "/admin/courses/review/scan", Some(json!({})))
        .await;
    assert_eq!(
        (sum["queued"].as_i64(), sum["autoApplied"].as_i64()),
        (Some(2), Some(0)),
        "{sum}"
    );
    let id = t.course_by_folder("edu/Python Course").await.unwrap();
    assert_eq!(t.detail(id).await["sections"].as_array().unwrap().len(), 1);
    let q = t
        .ok("GET", "/admin/courses/review?status=pending", None)
        .await;
    let sections = q["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "sections")
        .unwrap()
        .clone();
    assert_eq!(sections["proposal"]["preview"][1]["firstLesson"], "Part 7");
    // a second scan asks nothing again
    let again = t
        .ok("POST", "/admin/courses/review/scan", Some(json!({})))
        .await;
    assert_eq!(again["queued"], 0, "{again}");
    // accepted: two sections, undone: one again
    let sid = sections["id"].as_i64().unwrap();
    t.ok("POST", &format!("/admin/courses/review/{sid}/accept"), None)
        .await;
    assert_eq!(t.detail(id).await["sections"].as_array().unwrap().len(), 2);
    t.ok("POST", &format!("/admin/courses/review/{sid}/undo"), None)
        .await;
    assert_eq!(t.detail(id).await["sections"].as_array().unwrap().len(), 1);
    // rejected: nothing changes, and it cannot be accepted any more
    let (s, _) = t
        .call("POST", &format!("/admin/courses/review/{sid}/reject"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "it was undone, not pending");
    t.finish().await;
}

#[test]
fn the_models_answers_are_checked() {
    use tachyon_api::course_ai::*;
    let d = parse_details(&json!({"title": " Rust ", "instructor": "null", "category": "programming", "confidence": 1.4})).unwrap();
    assert_eq!(
        (
            d.title.as_str(),
            d.instructor,
            d.category.as_str(),
            d.confidence
        ),
        ("Rust", None, "Programming", 1.0)
    );
    assert!(
        parse_details(&json!({"title": "x"})).is_err(),
        "no confidence"
    );
    assert!(parse_details(&json!({"title": "", "confidence": 1})).is_err());
    let ok = parse_sections(&json!({"sections": [{"title": "A", "start": 1}, {"title": "B", "start": 5}], "confidence": 0.9}), 10).unwrap();
    assert_eq!(ok.0, [("A".to_owned(), 1), ("B".to_owned(), 5)]);
    for bad in [
        json!({"sections": [{"title": "A", "start": 2}], "confidence": 1}),
        json!({"sections": [{"title": "A", "start": 1}, {"title": "B", "start": 11}], "confidence": 1}),
        json!({"sections": [{"title": "A", "start": 1}, {"title": "B", "start": 1}], "confidence": 1}),
        json!({"sections": [], "confidence": 1}),
        json!({"sections": [{"title": "A", "start": 1}]}),
    ] {
        assert!(parse_sections(&bad, 10).is_err(), "{bad}");
    }
    let none = parse_structure(&json!({"merge": [{"courses": [1, 9], "confidence": 1}], "strays": [{"course": 9, "into": 1, "confidence": 1}]}), &[1, 2]).unwrap();
    assert_eq!(
        (none.merges.len(), none.strays.len()),
        (0, 0),
        "made-up ids are left out"
    );
    let s = parse_structure(&json!({"merge": [{"courses": [1, 2], "confidence": 0.9}], "strays": [{"course": 1, "into": 2, "confidence": 0.5}, {"course": 2, "into": 2, "confidence": 1}]}), &[1, 2]).unwrap();
    assert_eq!((s.merges.len(), s.strays.len()), (1, 1));
}

#[tokio::test]
async fn folders_that_are_parts_of_one_course_can_be_merged_and_split_again() {
    let Some(t) = T::new().await else { return };
    t.cat
        .upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
    t.cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let ingest = Ingester::new(t.cat.clone());
    ingest.refresh_libraries().await.unwrap();
    let mut ev = Vec::new();
    for part in ["Basics", "Advanced"] {
        for i in 1..=3 {
            ev.push(FileEvent::added(
                "disk",
                format!("edu/Rust Stuff/Rust {part}/{i:02} Lesson.mp4"),
                Some(10),
            ));
        }
    }
    ingest.ingest_events(ev).await.unwrap();
    let a = t
        .course_by_folder("edu/Rust Stuff/Rust Basics")
        .await
        .expect("part 1 is a course");
    let b = t
        .course_by_folder("edu/Rust Stuff/Rust Advanced")
        .await
        .unwrap();
    let before: Vec<String> = lesson_ids(&t.detail(a).await)
        .into_iter()
        .chain(lesson_ids(&t.detail(b).await))
        .collect();
    let base = fake_ai(|system, user| {
        if system.contains("tidy the details") {
            json!({"title": "x", "category": "Other", "confidence": 0.1}).to_string()
        } else if system.contains("check which course folders") {
            let ids: Vec<i64> = user["courses"].as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect();
            json!({"merge": [{"courses": ids, "confidence": 0.7, "explanation": "parts of one course"}], "strays": []}).to_string()
        } else {
            json!({"sections": [], "confidence": 0}).to_string()
        }
    })
    .await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "sk-x"}, "features": {"organise": true}, "retries": 0})),
    )
    .await;
    t.ok("POST", "/admin/courses/review/scan", Some(json!({})))
        .await;
    let q = t
        .ok("GET", "/admin/courses/review?status=pending", None)
        .await;
    let merge = q["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "merge")
        .expect("a merge waits")
        .clone();
    assert_eq!(merge["folder"], "edu/Rust Stuff");
    let id = merge["id"].as_i64().unwrap();
    t.ok("POST", &format!("/admin/courses/review/{id}/accept"), None)
        .await;
    let courses: i64 = sqlx::query_scalar("SELECT count(*) FROM course_info")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(courses, 1, "two folders, one course");
    let one = t.course_by_folder("edu/Rust Stuff").await.unwrap();
    let d = t.detail(one).await;
    assert_eq!(
        d["sections"].as_array().unwrap().len(),
        2,
        "each part is a section: {d}"
    );
    assert_eq!(lesson_ids(&d).len(), 6);
    // part 1's lessons kept their titles, so their progress is where it was
    let kept = lesson_ids(&d).iter().filter(|l| before.contains(l)).count();
    assert!(
        kept >= 3,
        "the lessons of the course that was kept are the same titles"
    );
    t.ok("POST", &format!("/admin/courses/review/{id}/undo"), None)
        .await;
    let courses: i64 = sqlx::query_scalar("SELECT count(*) FROM course_info")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(courses, 2, "split again");
    t.finish().await;
}
