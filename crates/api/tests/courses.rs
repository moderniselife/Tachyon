//! Courses end to end against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped with a note
//! when unset or unreachable): the list and detail routes with progress, "continue course",
//! marking lessons and sections done, the playback speed, library access, and resource downloads.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_source::{Source, SourceConfig, SourceKind as CfgKind};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks(HashMap<String, Arc<Source>>);
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        false
    }
    fn source(&self, name: &str) -> Option<Arc<Source>> {
        self.0.get(name).cloned()
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    source: SourceId,
    _root: tempfile::TempDir,
}

struct Course {
    id: TitleId,
    sections: Vec<TitleId>,
    lessons: Vec<TitleId>,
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
            "tachyon_courses_{}_{}",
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
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("edu/Rust")).unwrap();
        std::fs::write(
            root.path().join("edu/Rust/slides.pdf"),
            b"%PDF-1.4 hello slides",
        )
        .unwrap();
        std::fs::write(root.path().join("edu/Rust/code.zip"), b"PK-zip-bytes").unwrap();
        let src = Source::new(SourceConfig {
            name: "disk".into(),
            kind: CfgKind::Local,
            base_url: String::new(),
            root: Some(root.path().into()),
            user: None,
            password: None,
            max_connections: 4,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        })
        .unwrap();
        let source = cat
            .upsert_source("disk", SourceKind::Local, &json!({"root": root.path()}))
            .await
            .unwrap();
        let hooks = Hooks(HashMap::from([("disk".to_string(), Arc::new(src))]));
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(hooks),
        );
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            source,
            _root: root,
        })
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

    async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        range: Option<&str>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = &self.token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        if let Some(r) = range {
            req = req.header("range", r);
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        (
            status,
            headers,
            res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, _, b) = self.raw(method, path, body, None).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn admin(&mut self) {
        let (_, v) = self
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        self.token = Some(v["token"].as_str().unwrap().to_owned());
    }

    async fn guest(&self, name: &str, libraries: Option<Vec<i64>>) -> (String, i64) {
        let perms = match libraries {
            Some(l) => json!({"libraries": l}),
            None => json!({}),
        };
        let user = self.cat.create_user(name, "x", &perms).await.unwrap();
        let profile = self.cat.upsert_profile(user, name).await.unwrap();
        let token = Tokens::new(b"test-key".to_vec(), 3600).issue(
            user.0,
            profile.0,
            chrono::Utc::now().timestamp(),
        );
        (token, profile.0)
    }

    /// A course: `sections` is how many lessons each section has. Every lesson has a 10 minute file.
    async fn course(&self, lib: LibraryId, name: &str, category: &str, sections: &[i32]) -> Course {
        let show = self
            .cat
            .upsert_show(&NewTitle {
                library_id: Some(lib),
                overview: Some(format!("About {name}.")),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        sqlx::query("INSERT INTO course_info (title_id, instructor, category, source_id, folder) VALUES ($1, 'Ada', $2, $3, $4)")
            .bind(show.0)
            .bind(category)
            .bind(self.source.0)
            .bind(format!("edu/{name}"))
            .execute(self.cat.pool())
            .await
            .unwrap();
        let mut c = Course {
            id: show,
            sections: vec![],
            lessons: vec![],
        };
        for (si, n) in sections.iter().enumerate() {
            let s = si as i32 + 1;
            let season = self
                .cat
                .upsert_season(show, s, &NewTitle::new(format!("Section {s}")))
                .await
                .unwrap();
            c.sections.push(season);
            for e in 1..=*n {
                let ep = self
                    .cat
                    .upsert_episode(season, e, &NewTitle::new(format!("Lesson {s}.{e}")))
                    .await
                    .unwrap();
                let f = self
                    .cat
                    .upsert_file(
                        self.source,
                        &format!("edu/{name}/{s:02}/{e:02}.mp4"),
                        1_000,
                        None,
                        None,
                        &json!({}),
                    )
                    .await
                    .unwrap();
                self.cat.attach_file_to_title(f, ep).await.unwrap();
                sqlx::query("UPDATE files SET duration_ms = 600000 WHERE id = $1")
                    .bind(f.0)
                    .execute(self.cat.pool())
                    .await
                    .unwrap();
                c.lessons.push(ep);
            }
        }
        c
    }

    async fn resource(
        &self,
        c: &Course,
        owner: (Option<TitleId>, Option<TitleId>),
        name: &str,
        kind: &str,
        path: &str,
        size: i64,
    ) {
        sqlx::query("INSERT INTO course_resources (course_id, section_id, lesson_id, name, kind, source_id, path, size) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(c.id.0)
            .bind(owner.0.map(|t| t.0))
            .bind(owner.1.map(|t| t.0))
            .bind(name)
            .bind(kind)
            .bind(self.source.0)
            .bind(path)
            .bind(size)
            .execute(self.cat.pool())
            .await
            .unwrap();
    }
}

macro_rules! t {
    () => {
        match T::new().await {
            Some(t) => t,
            None => return,
        }
    };
}

#[tokio::test]
async fn a_courses_library_can_be_created_and_listed() {
    let mut t = t!();
    t.admin().await;
    let (s, v) = t
        .call(
            "POST",
            "/admin/libraries",
            Some(json!({"name": "Courses", "kind": "courses", "rules": [{"sources": ["disk"], "pathPrefixes": ["edu"], "excludePrefixes": [], "all": false}]})),
        )
        .await;
    assert!(s.is_success(), "{s} {v}");
    let libs = t.get("/libraries").await;
    let l = libs
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "Courses")
        .unwrap();
    assert_eq!(l["kind"], "courses");
    t.finish().await;
}

#[tokio::test]
async fn progress_continue_and_done() {
    let mut t = t!();
    let lib = t
        .cat
        .upsert_library("Courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let c = t
        .course(lib, "Rust for beginners", "Programming", &[2, 2])
        .await;
    t.resource(
        &c,
        (None, Some(c.lessons[0])),
        "slides.pdf",
        "pdf",
        "edu/Rust/slides.pdf",
        21,
    )
    .await;
    t.resource(
        &c,
        (Some(c.sections[1]), None),
        "code.zip",
        "archive",
        "edu/Rust/code.zip",
        12,
    )
    .await;
    t.admin().await;

    // a fresh course: nothing done, "continue" opens the first lesson
    let list = t.get("/courses").await;
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let card = &items[0];
    assert_eq!(card["title"], "Rust for beginners");
    assert_eq!(card["instructor"], "Ada");
    assert_eq!(card["lessonCount"], 4);
    assert_eq!(card["sectionCount"], 2);
    assert_eq!(card["percent"], 0);
    assert_eq!(card["durationMs"], 2_400_000);
    assert_eq!(card["continueLessonId"], c.lessons[0].0.to_string());
    assert_eq!(card["speed"], 1.0);
    assert_eq!(card["completed"], false);

    let d = t.get(&format!("/courses/{}", c.id.0)).await;
    assert_eq!(d["description"], "About Rust for beginners.");
    let secs = d["sections"].as_array().unwrap();
    assert_eq!(secs.len(), 2);
    assert_eq!(secs[0]["lessons"].as_array().unwrap().len(), 2);
    assert_eq!(secs[0]["lessons"][0]["index"], 1);
    assert_eq!(secs[1]["lessons"][1]["index"], 4);
    let r = &secs[0]["lessons"][0]["resources"][0];
    assert_eq!(r["name"], "slides.pdf");
    assert_eq!(r["mime"], "application/pdf");
    assert_eq!(secs[1]["resources"][0]["name"], "code.zip");
    assert_eq!(d["continue"]["resuming"], false);

    // half way through lesson 2: continue resumes it
    let (tok, prof) = t.guest("sam", None).await;
    let admin_tok = t.token.replace(tok).unwrap();
    t.cat
        .set_watch_state(ProfileId(prof), c.lessons[1], 300_000, false)
        .await
        .unwrap();
    let d = t.get(&format!("/courses/{}", c.id.0)).await;
    assert_eq!(d["continue"]["lessonId"], c.lessons[1].0.to_string());
    assert_eq!(d["continue"]["resuming"], true);
    assert_eq!(d["continue"]["positionMs"], 300_000);
    assert_eq!(d["sections"][0]["lessons"][1]["progress"], 0.5);
    assert_eq!(d["percent"], 0);

    // finish lesson 1 and 2 (lesson routes), section 1 is done, continue moves to section 2
    for l in [c.lessons[0], c.lessons[1]] {
        let (s, _) = t
            .call(
                "POST",
                &format!("/courses/{}/lessons/{}/done", c.id.0, l.0),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
    }
    let d = t.get(&format!("/courses/{}", c.id.0)).await;
    assert_eq!(d["percent"], 50);
    assert_eq!(d["completedLessons"], 2);
    assert_eq!(d["sections"][0]["percent"], 100);
    assert_eq!(d["sections"][0]["completed"], true);
    assert_eq!(d["sections"][1]["percent"], 0);
    assert_eq!(d["continue"]["lessonId"], c.lessons[2].0.to_string());
    assert_eq!(d["continue"]["sectionTitle"], "Section 2");

    // the whole second section done: the course is complete and continue starts over
    let (s, _) = t
        .call(
            "POST",
            &format!("/courses/{}/sections/{}/done", c.id.0, c.sections[1].0),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let list = t.get("/courses?status=completed").await;
    assert_eq!(list["items"][0]["percent"], 100);
    assert_eq!(list["items"][0]["completed"], true);
    assert_eq!(
        list["items"][0]["continueLessonId"],
        c.lessons[0].0.to_string()
    );
    assert_eq!(
        t.get("/courses?status=inprogress").await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // not done again: one lesson, then the section, then the course
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/courses/{}/lessons/{}/done", c.id.0, c.lessons[3].0),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let d = t.get(&format!("/courses/{}", c.id.0)).await;
    assert_eq!(d["percent"], 75);
    assert_eq!(d["continue"]["lessonId"], c.lessons[3].0.to_string());
    assert_eq!(
        t.get("/courses?status=inprogress").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (s, _) = t
        .call("DELETE", &format!("/courses/{}/done", c.id.0), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let list = t.get("/courses?status=notstarted").await;
    assert_eq!(list["items"][0]["percent"], 0);

    // another person's numbers are their own
    t.token = Some(admin_tok);
    let d = t.get(&format!("/courses/{}", c.id.0)).await;
    assert_eq!(d["percent"], 0);
    assert_eq!(d["completedLessons"], 0);
    t.finish().await;
}

#[tokio::test]
async fn done_routes_only_touch_the_course_they_name() {
    let mut t = t!();
    let lib = t
        .cat
        .upsert_library("Courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let a = t.course(lib, "Course A", "Design", &[1]).await;
    let b = t.course(lib, "Course B", "Business", &[1]).await;
    t.admin().await;
    // a lesson of B through A, a section as a lesson, and a missing course are all 404
    for (path, want) in [
        (
            format!("/courses/{}/lessons/{}/done", a.id.0, b.lessons[0].0),
            StatusCode::NOT_FOUND,
        ),
        (
            format!("/courses/{}/lessons/{}/done", a.id.0, a.sections[0].0),
            StatusCode::NOT_FOUND,
        ),
        (
            format!("/courses/{}/sections/{}/done", a.id.0, a.lessons[0].0),
            StatusCode::NOT_FOUND,
        ),
        ("/courses/99999/done".to_string(), StatusCode::NOT_FOUND),
        ("/courses/x/done".to_string(), StatusCode::NOT_FOUND),
    ] {
        let (s, _) = t.call("POST", &path, None).await;
        assert_eq!(s, want, "{path}");
    }
    assert_eq!(
        t.get(&format!("/courses/{}", b.id.0)).await["completedLessons"],
        0
    );
    t.finish().await;
}

#[tokio::test]
async fn speed_is_remembered_per_course_and_person() {
    let mut t = t!();
    let lib = t
        .cat
        .upsert_library("Courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let a = t.course(lib, "Course A", "Design", &[1]).await;
    let b = t.course(lib, "Course B", "Design", &[1]).await;
    t.admin().await;
    let (s, v) = t
        .call(
            "PUT",
            &format!("/courses/{}/speed", a.id.0),
            Some(json!({"speed": 1.25})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["speed"], 1.25);
    assert_eq!(t.get(&format!("/courses/{}", a.id.0)).await["speed"], 1.25);
    assert_eq!(t.get(&format!("/courses/{}", b.id.0)).await["speed"], 1.0);
    let list = t.get("/courses?sort=name").await;
    assert_eq!(list["items"][0]["speed"], 1.25);
    for bad in [0.1, 5.0] {
        let (s, _) = t
            .call(
                "PUT",
                &format!("/courses/{}/speed", a.id.0),
                Some(json!({"speed": bad})),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (s, _) = t
        .call(
            "PUT",
            &format!("/courses/{}/speed", a.id.0),
            Some(json!({"speed": 2.0})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.get(&format!("/courses/{}", a.id.0)).await["speed"], 2.0);
    let (s, _) = t
        .call("DELETE", &format!("/courses/{}/speed", a.id.0), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(t.get(&format!("/courses/{}", a.id.0)).await["speed"], 1.0);
    // not a course
    let show = t.cat.upsert_show(&NewTitle::new("A show")).await.unwrap();
    let (s, _) = t
        .call(
            "PUT",
            &format!("/courses/{}/speed", show.0),
            Some(json!({"speed": 1.5})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn filters_sorting_categories_and_library_access() {
    let mut t = t!();
    let open = t
        .cat
        .upsert_library("Courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let other = t
        .cat
        .upsert_library("Work courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let a = t.course(open, "Photoshop basics", "Design", &[2]).await;
    let _b = t.course(open, "Accounting 101", "Business", &[1]).await;
    let c = t.course(other, "Secret training", "Business", &[1]).await;
    // a course whose files are gone is not listed
    let gone = t.course(open, "Gone course", "Design", &[1]).await;
    sqlx::query("UPDATE files SET state = 'missing' WHERE title_id = $1")
        .bind(gone.lessons[0].0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.admin().await;

    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&t.get("/courses?sort=name").await),
        ["Accounting 101", "Photoshop basics", "Secret training"]
    );
    assert_eq!(
        names(&t.get(&format!("/courses?library={}", open.0)).await).len(),
        2
    );
    assert_eq!(
        names(&t.get("/courses?category=design").await),
        ["Photoshop basics"]
    );
    assert_eq!(
        names(&t.get("/courses?q=account").await),
        ["Accounting 101"]
    );
    assert_eq!(
        names(&t.get("/courses?q=ada").await).len(),
        3,
        "the instructor is searched too"
    );
    let cats = t.get("/courses/categories").await;
    assert_eq!(
        cats["categories"][0],
        json!({"name": "Business", "count": 2})
    );
    assert_eq!(cats["categories"][1], json!({"name": "Design", "count": 1}));

    // paging
    let p = t.get("/courses?sort=name&limit=2").await;
    assert_eq!(names(&p).len(), 2);
    let next = p["nextCursor"].as_str().unwrap();
    let p2 = t
        .get(&format!("/courses?sort=name&limit=2&cursor={next}"))
        .await;
    assert_eq!(names(&p2), ["Secret training"]);
    assert!(p2["nextCursor"].is_null());
    let (s, _) = t.call("GET", "/courses?status=nope", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // a person who may only see the first library
    let (tok, _) = t.guest("sam", Some(vec![open.0])).await;
    t.token = Some(tok);
    assert_eq!(
        names(&t.get("/courses?sort=name").await),
        ["Accounting 101", "Photoshop basics"]
    );
    assert_eq!(
        t.get("/courses/categories").await["categories"][0],
        json!({"name": "Business", "count": 1})
    );
    let (s, _) = t.call("GET", &format!("/courses/{}", c.id.0), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t
        .call("POST", &format!("/courses/{}/done", c.id.0), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t
        .call("GET", &format!("/courses?library={}", other.0), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.call("GET", &format!("/courses/{}", a.id.0), None).await;
    assert_eq!(s, StatusCode::OK);
    t.finish().await;
}

#[tokio::test]
async fn resources_download_with_ranges_and_stay_inside_their_course() {
    let mut t = t!();
    let lib = t
        .cat
        .upsert_library("Courses", LibraryKind::Courses, &json!({}))
        .await
        .unwrap();
    let a = t.course(lib, "Course A", "Design", &[1]).await;
    let b = t.course(lib, "Course B", "Design", &[1]).await;
    t.resource(
        &a,
        (None, Some(a.lessons[0])),
        "slides.pdf",
        "pdf",
        "edu/Rust/slides.pdf",
        21,
    )
    .await;
    t.resource(
        &a,
        (None, None),
        "code.zip",
        "archive",
        "edu/Rust/code.zip",
        12,
    )
    .await;
    t.admin().await;
    let d = t.get(&format!("/courses/{}", a.id.0)).await;
    let url = d["sections"][0]["lessons"][0]["resources"][0]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(url.starts_with(&format!("/api/v1/courses/{}/resources/", a.id.0)));
    let path = url.trim_start_matches("/api/v1");
    let (s, h, body) = t.raw("GET", path, None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, b"%PDF-1.4 hello slides");
    assert_eq!(h["content-type"], "application/pdf");
    assert_eq!(
        h["content-disposition"],
        "attachment; filename=\"slides.pdf\""
    );
    let (s, _, body) = t.raw("GET", path, None, Some("bytes=0-7")).await;
    assert_eq!(s, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, b"%PDF-1.4");
    // course wide file
    assert_eq!(d["resources"][0]["name"], "code.zip");
    let rid = d["resources"][0]["id"].as_str().unwrap();
    // the same resource asked through another course is not found
    let (s, _, _) = t
        .raw(
            "GET",
            &format!("/courses/{}/resources/{rid}/file", b.id.0),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn course_folders_are_suggested_until_a_courses_library_covers_them() {
    let mut t = t!();
    let movies = t
        .cat
        .upsert_library(
            "Everything",
            LibraryKind::Mixed,
            &json!({"rules": [{"all": true}]}),
        )
        .await
        .unwrap();
    // misc/edu holds a course (filed in Everything for now), movies/ is just films
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(movies),
            ..NewTitle::new("Some course")
        })
        .await
        .unwrap();
    let season = t
        .cat
        .upsert_season(show, 1, &NewTitle::new("S"))
        .await
        .unwrap();
    let ep = t
        .cat
        .upsert_episode(season, 1, &NewTitle::new("E"))
        .await
        .unwrap();
    for (path, title) in [
        ("misc/edu/Some course/01 Intro.mp4", Some(ep)),
        ("misc/edu/Some course/02 Next.mp4", None),
        ("Edu/Other/01.mp4", None),
        ("movies/Heat (1995)/Heat.mkv", None),
        ("edu.mkv", None),
    ] {
        let f = t
            .cat
            .upsert_file(t.source, path, 100, None, None, &json!({}))
            .await
            .unwrap();
        if let Some(title) = title {
            t.cat.attach_file_to_title(f, title).await.unwrap();
        }
    }
    t.admin().await;
    let v = t.get("/admin/libraries/suggestions").await;
    let s = v["suggestions"].as_array().unwrap();
    assert_eq!(s.len(), 2, "{v}");
    let edu = s.iter().find(|x| x["pathPrefix"] == "misc/edu").unwrap();
    assert_eq!(edu["kind"], "courses");
    assert_eq!(edu["source"], "disk");
    assert_eq!(edu["files"], 2);
    assert_eq!(edu["currentLibrary"], "Everything");
    assert_eq!(edu["rules"][0]["pathPrefixes"][0], "misc/edu");
    assert!(s.iter().any(|x| x["pathPrefix"] == "Edu"));

    // accepting the suggestion creates the library with exactly those rules; it is not suggested again
    let (st, _) = t
        .call(
            "POST",
            "/admin/libraries",
            Some(json!({"name": "Courses", "kind": "courses", "rules": edu["rules"]})),
        )
        .await;
    assert!(st.is_success());
    let v = t.get("/admin/libraries/suggestions").await;
    let left: Vec<&str> = v["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["pathPrefix"].as_str().unwrap())
        .collect();
    assert_eq!(left, ["Edu"]);
    t.finish().await;
}

#[tokio::test]
async fn scanned_courses_show_up_in_the_api_and_stay_out_of_review() {
    let mut t = t!();
    t.cat
        .upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
    let ingest = tachyon_ingest::Ingester::new(t.cat.clone());
    ingest.refresh_libraries().await.unwrap();
    let ev = |p: &str, size: u64| tachyon_ingest::FileEvent::added("disk", p, Some(size));
    ingest
        .ingest_events(vec![
            ev("edu/Udemy - Rust Bootcamp [FreeCourseSite.com]/Section 2 - Basics/10. Ten.mp4", 1000),
            ev("edu/Udemy - Rust Bootcamp [FreeCourseSite.com]/Section 2 - Basics/2. Two.mp4", 1000),
            ev("edu/Udemy - Rust Bootcamp [FreeCourseSite.com]/Section 1 - Intro/001 Welcome.mp4", 1000),
            ev("edu/Udemy - Rust Bootcamp [FreeCourseSite.com]/Section 1 - Intro/001 Welcome - slides.pdf", 21),
            ev("edu/Rust/slides.pdf", 21),
        ])
        .await
        .unwrap();
    sqlx::query(
        "UPDATE files SET duration_ms = 300000 WHERE release ? 'course' AND NOT release ? 'media'",
    )
    .execute(t.cat.pool())
    .await
    .unwrap();
    t.admin().await;
    let list = t.get("/courses").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    let c = &list["items"][0];
    assert_eq!(c["title"], "Rust Bootcamp");
    assert_eq!(c["sectionCount"], 2);
    assert_eq!(c["lessonCount"], 3);
    let d = t
        .get(&format!("/courses/{}", c["id"].as_str().unwrap()))
        .await;
    let titles: Vec<&str> = d["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["lessons"].as_array().unwrap())
        .map(|l| l["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Welcome", "Two", "Ten"]);
    assert_eq!(d["sections"][0]["title"], "Intro");
    assert_eq!(
        d["sections"][0]["lessons"][0]["resources"][0]["name"],
        "001 Welcome - slides.pdf"
    );
    // the lesson plays like an episode would: it is a playable title the usual routes know
    let lesson = d["sections"][0]["lessons"][0]["id"].as_str().unwrap();
    let title = t.get(&format!("/titles/{lesson}")).await;
    assert_eq!(title["kind"], "episode");
    // the library lists it as a course; Review has nothing to say about it
    let libs = t.get("/libraries").await;
    assert_eq!(
        libs.as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Courses")
            .unwrap()["count"],
        1
    );
    let review = t.get("/admin/review/matches").await;
    assert_eq!(review["total"], 0, "{review}");
    // the first lesson's own file path read as a lesson; no movie was made of anything
    let movies: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE kind = 'movie'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(movies, 0);
    t.finish().await;
}
