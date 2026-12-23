//! Rules for files that are not in any library (admin Libraries page).
//!
//! The files no library rule takes are grouped by source and top folder (one level deeper when
//! a folder holds both films and shows), each group with its file count, size and a guess of
//! what it holds from the release parser (episodes mean Shows, single films Movies, then music,
//! books and courses). The admin adds a rule for a group to a library (which files only that
//! folder again) or leaves it out; what is left out is remembered in `library_left_out`.
//! Everything is aggregated in SQL: nothing here reads files one by one.

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin::{AdminAuthed, LibraryIn, RuleIn};
use crate::admin_queries as aq;
use crate::{ApiError, ApiState};

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/libraries/unassigned", get(unassigned))
        .route("/libraries/suggestions/add", post(add_rule))
        .route(
            "/libraries/left-out",
            post(leave_out).delete(undo_leave_out),
        )
}

/// More than this many groups are cut off (the biggest come first).
const MAX_GROUPS: usize = 60;
/// A folder inside a top folder becomes a group of its own when its guess differs from the rest
/// of the top folder and it holds at least this many files and 1% of the top folder's.
const MIN_SPLIT_FILES: i64 = 20;
/// At most this many such folders per top folder.
const MAX_SPLITS: usize = 12;

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Agg {
    pub files: i64,
    pub bytes: i64,
    pub episodes: i64,
    pub movies: i64,
    pub music: i64,
    pub books: i64,
    pub courses: i64,
}

impl Agg {
    fn add(&mut self, o: &Agg) {
        self.files += o.files;
        self.bytes += o.bytes;
        self.episodes += o.episodes;
        self.movies += o.movies;
        self.music += o.music;
        self.books += o.books;
        self.courses += o.courses;
    }

    /// What most of these files look like: a library kind, or `None` when nothing says.
    pub fn guess(&self) -> Option<&'static str> {
        if self.files == 0 {
            return None;
        }
        if self.courses * 2 > self.files {
            return Some("courses");
        }
        if self.music * 2 > self.files {
            return Some("music");
        }
        if self.books * 2 > self.files {
            return Some("books");
        }
        if self.episodes + self.movies == 0 {
            return None;
        }
        Some(if self.episodes >= self.movies {
            "shows"
        } else {
            "movies"
        })
    }
}

/// One row of the SQL: files of a source under `top` (and `sub`, when the path is deeper).
pub(crate) struct Row {
    pub source: String,
    pub top: String,
    pub sub: String,
    pub agg: Agg,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Group {
    pub source: String,
    pub prefix: String,
    pub excludes: Vec<String>,
    pub agg: Agg,
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_owned()
    } else if b.is_empty() {
        a.to_owned()
    } else {
        format!("{a}/{b}")
    }
}

/// Groups by source and top folder; a top folder whose sub-folders disagree about what they
/// hold (asiandrama: shows, asiandrama/movies: films) gives the odd ones a group of their own,
/// and the main group excludes them so the rules match what is shown.
pub(crate) fn build_groups(rows: Vec<Row>) -> Vec<Group> {
    let mut tops: BTreeMap<(String, String), Vec<Row>> = BTreeMap::new();
    for r in rows {
        tops.entry((r.source.clone(), r.top.clone()))
            .or_default()
            .push(r);
    }
    let mut out = Vec::new();
    for ((source, top), subs) in tops {
        let mut all = Agg::default();
        for r in &subs {
            all.add(&r.agg);
        }
        // Weigh the guesses of the sub-folders by their files.
        let mut votes: BTreeMap<&'static str, i64> = BTreeMap::new();
        let mut guesses: Vec<(usize, Option<&'static str>)> = Vec::new();
        for (i, r) in subs.iter().enumerate() {
            let g = if r.sub.is_empty() {
                None
            } else {
                r.agg.guess()
            };
            if let Some(g) = g {
                *votes.entry(g).or_default() += r.agg.files;
            }
            guesses.push((i, g));
        }
        let main = votes
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(k, _)| *k)
            .or_else(|| all.guess());
        let mut split: Vec<usize> = guesses
            .iter()
            .filter(|(i, g)| {
                !top.is_empty()
                    && g.is_some()
                    && *g != main
                    && subs[*i].agg.files >= MIN_SPLIT_FILES
                    && subs[*i].agg.files * 100 >= all.files
            })
            .map(|(i, _)| *i)
            .collect();
        split.sort_by_key(|i| std::cmp::Reverse(subs[*i].agg.files));
        split.truncate(MAX_SPLITS);
        let mut main_agg = Agg::default();
        let mut excludes = Vec::new();
        for (i, r) in subs.iter().enumerate() {
            if split.contains(&i) {
                excludes.push(join(&top, &r.sub));
                out.push(Group {
                    source: source.clone(),
                    prefix: join(&top, &r.sub),
                    excludes: Vec::new(),
                    agg: r.agg.clone(),
                });
            } else {
                main_agg.add(&r.agg);
            }
        }
        excludes.sort();
        if main_agg.files > 0 {
            out.push(Group {
                source,
                prefix: top,
                excludes,
                agg: main_agg,
            });
        }
    }
    out.sort_by(|a, b| {
        b.agg
            .bytes
            .cmp(&a.agg.bytes)
            .then_with(|| (&a.source, &a.prefix).cmp(&(&b.source, &b.prefix)))
    });
    out
}

/// Whether a stored library rule (the `rules_out` form) already takes everything under `prefix`
/// of `source`: such files are only waiting for "Refresh assignment".
fn rule_takes(rule: &Value, source: &str, prefix: &str, carved_out: &[String]) -> bool {
    let list = |k: &str| -> Vec<String> {
        rule[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim_matches('/').to_lowercase()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let (sources, prefixes, excludes) = (
        list("sources"),
        list("pathPrefixes"),
        list("excludePrefixes"),
    );
    let all = rule["all"].as_bool() == Some(true);
    if sources.is_empty() && prefixes.is_empty() && !all {
        return false;
    }
    if !sources.is_empty() && !sources.iter().any(|s| s.eq_ignore_ascii_case(source)) {
        return false;
    }
    let p = prefix.trim_matches('/').to_lowercase();
    let under = |x: &str| x.is_empty() || p == x || p.starts_with(&format!("{x}/"));
    if !prefixes.is_empty() && !prefixes.iter().any(|x| under(x)) {
        return false;
    }
    // An exclusion inside the group (or covering it) means the rule takes only part of it,
    // unless the group itself leaves that folder to another group.
    !excludes.iter().any(|x| {
        let own = carved_out
            .iter()
            .any(|c| c.trim_matches('/').eq_ignore_ascii_case(x));
        !own && (under(x) || x.starts_with(&format!("{p}/")) || p.is_empty())
    })
}

fn pretty(kind: &str) -> &'static str {
    match kind {
        "movies" => "Movies",
        "shows" => "Shows",
        "music" => "Music",
        "books" => "Books",
        "courses" => "Courses",
        _ => "Library",
    }
}

/// The libraries a group of this kind may be added to: the same kind first, then the loose ones.
fn fits(lib_kind: &str, guess: &str) -> bool {
    lib_kind == guess || lib_kind == "mixed" || (guess == "shows" && lib_kind == "anime")
}

/// The files that no library holds, as the stats count them (the title, its season's or its
/// show's library is empty), one row per source and first two folders.
const UNASSIGNED_SQL: &str = "
    SELECT s.name,
           CASE WHEN strpos(f.path, '/') > 0 THEN split_part(f.path, '/', 1) ELSE '' END,
           CASE WHEN length(f.path) - length(replace(f.path, '/', '')) >= 2 THEN split_part(f.path, '/', 2) ELSE '' END,
           count(*), coalesce(sum(f.size), 0)::bigint,
           count(*) FILTER (WHERE coalesce(f.release->>'kind', '') = 'Episode' OR coalesce(t.kind::text, '') = 'episode'),
           count(*) FILTER (WHERE (coalesce(f.release->>'kind', '') = 'Movie' OR coalesce(t.kind::text, '') = 'movie')
                              AND NOT (coalesce(f.release->>'kind', '') = 'Episode' OR coalesce(t.kind::text, '') = 'episode')),
           count(*) FILTER (WHERE lower(f.path) ~ '\\.(mp3|flac|m4a|ogg|opus|wav|aac|wma|alac)$'),
           count(*) FILTER (WHERE lower(f.path) ~ '\\.(epub|mobi|azw3?|pdf|cbz|cbr|fb2)$'),
           count(*) FILTER (WHERE f.release ? 'course')
    FROM files f
    JOIN sources s ON s.id = f.source_id
    LEFT JOIN titles t ON t.id = f.title_id
    LEFT JOIN titles se ON se.id = t.parent_id
    LEFT JOIN titles sh ON sh.id = se.parent_id
    WHERE f.state = 'available' AND coalesce(t.library_id, se.library_id, sh.library_id) IS NULL
    GROUP BY 1, 2, 3";

type SqlRow = (String, String, String, i64, i64, i64, i64, i64, i64, i64);

fn rows_of(r: Vec<SqlRow>) -> Vec<Row> {
    r.into_iter()
        .map(
            |(source, top, sub, files, bytes, episodes, movies, music, books, courses)| Row {
                source,
                top,
                sub,
                agg: Agg {
                    files,
                    bytes,
                    episodes,
                    movies,
                    music,
                    books,
                    courses,
                },
            },
        )
        .collect()
}

/// `GET /admin/libraries/unassigned`: the groups, what is left out, and totals.
async fn unassigned(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let rows = rows_of(sqlx::query_as(UNASSIGNED_SQL).fetch_all(pool).await?);
    let libs = aq::libraries(pool).await?;
    let left: Vec<(String, String)> = sqlx::query_as(
        "SELECT source, path_prefix FROM library_left_out ORDER BY source, path_prefix",
    )
    .fetch_all(pool)
    .await?;
    let groups = build_groups(rows);
    let rules: Vec<Value> = libs
        .iter()
        .flat_map(|l| crate::admin::rules_out(&l.rules))
        .collect();

    let (mut total, mut waiting, mut left_out) = (Agg::default(), Agg::default(), Agg::default());
    let mut shown = Vec::new();
    for g in &groups {
        total.add(&g.agg);
        let is_left = left
            .iter()
            .any(|(s, p)| *s == g.source && (p.is_empty() || *p == g.prefix));
        let by_rule = !is_left
            && rules
                .iter()
                .any(|r| rule_takes(r, &g.source, &g.prefix, &g.excludes));
        if is_left {
            left_out.add(&g.agg);
        } else if by_rule {
            waiting.add(&g.agg);
        }
        let guess = g.agg.guess();
        let fit: Vec<Value> = guess
            .map(|k| {
                libs.iter()
                    .filter(|l| fits(&l.kind, k))
                    .map(|l| json!({ "id": l.id.to_string(), "name": l.name, "kind": l.kind }))
                    .collect()
            })
            .unwrap_or_default();
        if by_rule {
            continue;
        }
        shown.push(json!({
            "source": g.source, "pathPrefix": g.prefix, "excludePrefixes": g.excludes,
            "files": g.agg.files, "bytes": g.agg.bytes,
            "guess": guess,
            "counts": { "episodes": g.agg.episodes, "movies": g.agg.movies, "music": g.agg.music, "books": g.agg.books, "courses": g.agg.courses },
            "libraries": fit,
            "newLibraryName": guess.map(pretty),
            "leftOut": is_left,
        }));
    }
    let cut = shown.len().saturating_sub(MAX_GROUPS);
    shown.truncate(MAX_GROUPS);
    let open = Agg {
        files: total.files - waiting.files - left_out.files,
        bytes: total.bytes - waiting.bytes - left_out.bytes,
        ..Default::default()
    };
    Ok(Json(json!({
        "groups": shown,
        "moreGroups": cut,
        "totals": {
            "files": total.files, "bytes": total.bytes,
            "needRule": { "files": open.files, "bytes": open.bytes },
            "leftOut": { "files": left_out.files, "bytes": left_out.bytes },
            "waitingForRefresh": { "files": waiting.files, "bytes": waiting.bytes },
        },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddIn {
    source: String,
    #[serde(default)]
    path_prefix: String,
    #[serde(default)]
    exclude_prefixes: Vec<String>,
    /// The library to add the rule to; when absent a library is created from `kind` and `name`.
    library_id: Option<String>,
    kind: Option<String>,
    name: Option<String>,
}

/// `POST /admin/libraries/suggestions/add`: write the rule, then give only those files their library.
async fn add_rule(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<AddIn>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let prefix = b.path_prefix.trim().trim_matches('/').to_owned();
    let rule = RuleIn {
        sources: vec![b.source.clone()],
        path_prefixes: if prefix.is_empty() {
            vec![]
        } else {
            vec![prefix.clone()]
        },
        exclude_prefixes: b.exclude_prefixes.clone(),
        all: false,
    };
    let libs = aq::libraries(pool).await?;
    let (name, kind, mut rules, existing) = match &b.library_id {
        Some(id) => {
            let l = libs
                .iter()
                .find(|l| l.id.to_string() == *id)
                .ok_or_else(|| ApiError::not_found("no such library"))?;
            let rules: Vec<RuleIn> = crate::admin::rules_out(&l.rules)
                .into_iter()
                .map(crate::admin::rule_in_of)
                .collect();
            (l.name.clone(), l.kind.clone(), rules, Some(l.id))
        }
        None => (
            b.name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .ok_or_else(|| ApiError::bad_request("name the new library"))?,
            b.kind
                .clone()
                .ok_or_else(|| ApiError::bad_request("say what kind of library to create"))?,
            Vec::new(),
            None,
        ),
    };
    rules.push(rule);
    let (name, kind, stored) =
        crate::admin::check_library(pool, LibraryIn { name, kind, rules }).await?;
    match existing {
        Some(id) => {
            aq::update_library(pool, id, &name, &kind, &stored).await?;
        }
        None => {
            aq::insert_library(pool, &name, &kind, &stored).await?;
        }
    }
    st.admin.hooks.reload_libraries().await;
    let r = st
        .admin
        .hooks
        .refresh_libraries_in(&b.source, &prefix)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    crate::admin::clear_cache(&st);
    Ok(Json(r))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LeftOutIn {
    source: String,
    #[serde(default)]
    path_prefix: String,
}

/// `POST /admin/libraries/left-out`: keep this folder out of the suggestions for good.
async fn leave_out(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<LeftOutIn>,
) -> Result<Json<Value>, ApiError> {
    sqlx::query(
        "INSERT INTO library_left_out (source, path_prefix) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(&b.source)
    .bind(b.path_prefix.trim().trim_matches('/'))
    .execute(st.catalog.pool())
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /admin/libraries/left-out?source=&pathPrefix=`: suggest it again.
async fn undo_leave_out(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(b): Query<LeftOutIn>,
) -> Result<Json<Value>, ApiError> {
    sqlx::query("DELETE FROM library_left_out WHERE source = $1 AND path_prefix = $2")
        .bind(&b.source)
        .bind(b.path_prefix.trim().trim_matches('/'))
        .execute(st.catalog.pool())
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(source: &str, top: &str, sub: &str, files: i64, eps: i64, movies: i64) -> Row {
        Row {
            source: source.into(),
            top: top.into(),
            sub: sub.into(),
            agg: Agg {
                files,
                bytes: files * 1000,
                episodes: eps,
                movies,
                ..Default::default()
            },
        }
    }

    #[test]
    fn a_folder_of_shows_with_a_movies_folder_inside_is_split() {
        let g = build_groups(vec![
            row("dav", "kdrama", "A", 300, 300, 0),
            row("dav", "kdrama", "B", 200, 200, 0),
            row("dav", "asiandrama", "C", 500, 500, 0),
            row("dav", "asiandrama", "movies", 120, 0, 120),
        ]);
        let by = |p: &str| g.iter().find(|x| x.prefix == p).unwrap();
        assert_eq!(by("kdrama").agg.guess(), Some("shows"));
        assert_eq!(by("kdrama").agg.files, 500);
        assert_eq!(by("asiandrama").agg.guess(), Some("shows"));
        assert_eq!(
            by("asiandrama").excludes,
            vec!["asiandrama/movies".to_string()]
        );
        assert_eq!(by("asiandrama/movies").agg.guess(), Some("movies"));
        assert_eq!(g.len(), 3);
    }

    #[test]
    fn a_tiny_odd_folder_stays_in_its_top_folder() {
        let g = build_groups(vec![
            row("dav", "tv", "A", 5000, 5000, 0),
            row("dav", "tv", "x", 3, 0, 3),
        ]);
        assert_eq!(g.len(), 1);
        assert!(g[0].excludes.is_empty());
        assert_eq!(g[0].agg.files, 5003);
    }

    #[test]
    fn guesses() {
        let a = |eps, movies, music, books, courses| Agg {
            files: 10,
            episodes: eps,
            movies,
            music,
            books,
            courses,
            ..Default::default()
        };
        assert_eq!(a(6, 4, 0, 0, 0).guess(), Some("shows"));
        assert_eq!(a(1, 9, 0, 0, 0).guess(), Some("movies"));
        assert_eq!(a(0, 0, 9, 0, 0).guess(), Some("music"));
        assert_eq!(a(0, 0, 0, 7, 0).guess(), Some("books"));
        assert_eq!(a(0, 0, 0, 0, 8).guess(), Some("courses"));
        assert_eq!(a(0, 0, 1, 0, 0).guess(), None);
    }

    #[test]
    fn a_rule_that_already_takes_a_folder_is_not_suggested_again() {
        let r = json!({"sources": ["dav"], "pathPrefixes": ["kdrama"], "excludePrefixes": [], "all": false});
        assert!(rule_takes(&r, "dav", "kdrama", &[]));
        assert!(rule_takes(&r, "dav", "KDrama/Show", &[]));
        assert!(!rule_takes(&r, "dav", "asiandrama", &[]));
        assert!(!rule_takes(&r, "other", "kdrama", &[]));
        let x = json!({"sources": ["dav"], "pathPrefixes": ["kdrama"], "excludePrefixes": ["kdrama/x"], "all": false});
        assert!(!rule_takes(&x, "dav", "kdrama", &[]));
        assert!(rule_takes(&x, "dav", "kdrama", &["kdrama/x".to_string()]));
    }
}
