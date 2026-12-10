//! The `/Items` query: parsing the parameters clients send and turning them into SQL that returns
//! title ids (the rows are then loaded with [`crate::store::items_by_ids`]).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sqlx::PgPool;
use tachyon_jellyfin_api::Guid;

use crate::error::JfResult;
use crate::ids::{self, IdKind};
use crate::params::Params;
use crate::store::PLAYABLE;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemsQuery {
    pub parent: Option<Guid>,
    pub recursive: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub sort_by: Vec<String>,
    /// `true` = descending, parallel to `sort_by` (the last value repeats).
    pub desc: Vec<bool>,
    pub start: i64,
    pub limit: Option<i64>,
    pub total: bool,
    pub fields: HashSet<String>,
    pub filters: HashSet<String>,
    pub is_played: Option<bool>,
    pub is_favorite: Option<bool>,
    pub search: Option<String>,
    pub ids: Vec<Guid>,
    pub genres: Vec<String>,
    pub years: Vec<i32>,
    pub name_starts_with: Option<String>,
    pub name_starts_with_or_greater: Option<String>,
    pub name_less_than: Option<String>,
    pub media_types: HashSet<String>,
    pub index_number: Option<i32>,
    pub parent_index_number: Option<i32>,
}

impl ItemsQuery {
    pub fn from_params(p: &Params) -> Self {
        let lower = |k: &str| {
            p.list(k)
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect::<Vec<_>>()
        };
        Self {
            parent: p
                .guid("parentid")
                .or_else(|| p.guid("seriesid"))
                .filter(|g| !g.is_nil()),
            recursive: p.bool("recursive").unwrap_or(false),
            include: lower("includeitemtypes"),
            exclude: lower("excludeitemtypes"),
            sort_by: lower("sortby"),
            desc: p
                .list("sortorder")
                .iter()
                .map(|s| s.eq_ignore_ascii_case("descending"))
                .collect(),
            start: p.i64("startindex").unwrap_or(0).max(0),
            limit: p.i64("limit").filter(|l| *l >= 0),
            total: p.bool("enabletotalrecordcount").unwrap_or(true),
            fields: p.set("fields"),
            filters: p.set("filters"),
            is_played: p.bool("isplayed"),
            is_favorite: p.bool("isfavorite"),
            search: p.get("searchterm").map(str::to_owned),
            ids: p.guids("ids"),
            genres: p.list("genres"),
            years: p
                .list("years")
                .iter()
                .filter_map(|y| y.parse().ok())
                .collect(),
            name_starts_with: p.get("namestartswith").map(str::to_owned),
            name_starts_with_or_greater: p.get("namestartswithorgreater").map(str::to_owned),
            name_less_than: p.get("namelessthan").map(str::to_owned),
            media_types: p.set("mediatypes"),
            index_number: p.i64("indexnumber").map(|n| n as i32),
            parent_index_number: p.i64("parentindexnumber").map(|n| n as i32),
        }
    }
}

/// Where the candidate titles come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    Library(i64),
    Show(i64),
    Season(i64),
    /// An explicit list of title ids.
    Ids(Vec<i64>),
    /// Everything (recursive, no parent).
    All,
    /// No parent, not recursive: the library views.
    Views,
    /// Nothing can match (a movie or episode as parent, an unknown id).
    Empty,
}

pub async fn resolve_scope(pool: &PgPool, q: &ItemsQuery) -> JfResult<Scope> {
    if !q.ids.is_empty() {
        return Ok(Scope::Ids(
            q.ids
                .iter()
                .filter_map(|g| match ids::parse(*g) {
                    Some((IdKind::Title, id)) => Some(id as i64),
                    _ => None,
                })
                .collect(),
        ));
    }
    let Some(parent) = q.parent else {
        return Ok(if q.recursive {
            Scope::All
        } else {
            Scope::Views
        });
    };
    Ok(match ids::parse(parent) {
        Some((IdKind::Library, id)) => Scope::Library(id as i64),
        Some((IdKind::Title, id)) => {
            match crate::store::title_kind(pool, id as i64).await?.as_deref() {
                Some("show") => Scope::Show(id as i64),
                Some("season") => Scope::Season(id as i64),
                _ => Scope::Empty,
            }
        }
        _ => Scope::Empty,
    })
}

/// Tachyon title kinds for Jellyfin `BaseItemKind` names (lower case). Unknown names map to nothing.
fn kinds_for(types: &[String]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for t in types {
        match t.as_str() {
            "movie" => out.push("movie"),
            "series" => out.push("show"),
            "season" => out.push("season"),
            "episode" => out.push("episode"),
            _ => {}
        }
    }
    out
}

/// The title kinds a query can return, or empty when nothing can match.
pub fn allowed_kinds(q: &ItemsQuery, scope: &Scope) -> Vec<&'static str> {
    if matches!(scope, Scope::Empty | Scope::Views) {
        return Vec::new();
    }
    if !q.media_types.is_empty() && !q.media_types.contains("video") {
        return Vec::new();
    }
    let mut kinds: Vec<&'static str> = match scope {
        Scope::Library(_) if !q.recursive => vec!["movie", "show"],
        Scope::Show(_) if !q.recursive => vec!["season"],
        Scope::Show(_) => vec!["season", "episode"],
        Scope::Season(_) => vec!["episode"],
        _ => vec!["movie", "show", "season", "episode"],
    };
    if !q.include.is_empty() {
        let inc = kinds_for(&q.include);
        kinds.retain(|k| inc.contains(k));
    }
    let exc = kinds_for(&q.exclude);
    kinds.retain(|k| !exc.contains(k));
    kinds
}

/// SQL for "this title is played for the profile": movies and episodes by their own state, shows
/// and seasons when none of their playable episodes is unplayed.
fn played_sql(profile: i64) -> String {
    format!(
        "(CASE WHEN t.kind IN ('movie', 'episode') THEN coalesce(w.played, false)
              ELSE NOT EXISTS (SELECT 1 FROM titles s JOIN titles e ON e.parent_id = s.id
                               LEFT JOIN watch_state w2 ON w2.profile_id = {profile} AND w2.title_id = e.id
                               WHERE ((t.kind = 'show' AND s.parent_id = t.id) OR (t.kind = 'season' AND s.id = t.id))
                                 AND w2.played IS NOT TRUE
                                 AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')) END)"
    )
}

fn sort_expr(key: &str) -> Option<&'static str> {
    Some(match key {
        "sortname" | "name" => "t.sort_name",
        "datecreated" | "datelastcontentadded" | "dateadded" => "t.added_at",
        "premieredate" => "coalesce(t.air_date, make_date(t.year, 1, 1))",
        "productionyear" => "t.year",
        "communityrating" | "criticrating" => "(CASE WHEN jsonb_typeof(t.metadata->'rating') = 'number' THEN (t.metadata->>'rating')::float8 END)",
        "random" => "random()",
        "dateplayed" => "w.last_played",
        "playcount" => "w.play_count",
        "indexnumber" => "coalesce(t.episode_number, t.season_number)",
        "parentindexnumber" => "p.season_number",
        "seriessortname" => "(CASE t.kind WHEN 'episode' THEN g.sort_name WHEN 'season' THEN p.sort_name ELSE t.sort_name END)",
        _ => return None,
    })
}

enum Bind {
    Str(String),
    Strs(Vec<String>),
}

pub struct Built {
    from_where: String,
    binds: Vec<Bind>,
    order: String,
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Builds the FROM/WHERE/ORDER pieces. `search_ids` are the ids a search term matched (relevance order).
pub fn build(
    q: &ItemsQuery,
    scope: &Scope,
    kinds: &[&str],
    profile: i64,
    search_ids: Option<&[i64]>,
    limits: &crate::store::Limits,
) -> Built {
    let mut binds: Vec<Bind> = Vec::new();
    let mut bind = |b: Bind| {
        binds.push(b);
        binds.len()
    };
    let mut wh: Vec<String> = Vec::new();
    wh.push(format!(
        "t.kind IN ({})",
        kinds
            .iter()
            .map(|k| format!("'{k}'"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    match scope {
        Scope::Library(l) if !q.recursive => wh.push(format!("t.library_id = {l}")),
        Scope::Library(l) => wh.push(format!(
            "coalesce(t.library_id, p.library_id, g.library_id) = {l}"
        )),
        Scope::Show(s) if !q.recursive => wh.push(format!("t.parent_id = {s}")),
        Scope::Show(s) => wh.push(format!("(t.parent_id = {s} OR p.parent_id = {s})")),
        Scope::Season(s) => wh.push(format!("t.parent_id = {s}")),
        Scope::Ids(ids) => wh.push(format!(
            "t.id = ANY(ARRAY[{}]::bigint[])",
            ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        )),
        Scope::All | Scope::Views | Scope::Empty => {}
    }
    wh.push(format!("({PLAYABLE})"));
    wh.extend(limits.sql());

    if let Some(ids) = search_ids {
        wh.push(format!(
            "t.id = ANY(ARRAY[{}]::bigint[])",
            ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        ));
    }
    let played = played_sql(profile);
    let mut want_played: Option<bool> = q.is_played;
    for f in &q.filters {
        match f.as_str() {
            "isplayed" => want_played = Some(true),
            "isunplayed" => want_played = Some(false),
            "isresumable" => wh.push(
                "(w.position_ms > 0 AND w.played IS NOT TRUE AND t.kind IN ('movie', 'episode'))"
                    .into(),
            ),
            "isfavorite" => wh.push("fav.title_id IS NOT NULL".into()),
            "isfolder" => wh.push("t.kind IN ('show', 'season')".into()),
            "isnotfolder" => wh.push("t.kind IN ('movie', 'episode')".into()),
            _ => {}
        }
    }
    match want_played {
        Some(true) => wh.push(played.clone()),
        Some(false) => wh.push(format!("NOT {played}")),
        None => {}
    }
    match q.is_favorite {
        Some(true) => wh.push("fav.title_id IS NOT NULL".into()),
        Some(false) => wh.push("fav.title_id IS NULL".into()),
        None => {}
    }
    if !q.genres.is_empty() {
        let n = bind(Bind::Strs(q.genres.clone()));
        wh.push(format!("t.metadata->'genres' ?| ${n}::text[]"));
    }
    if !q.years.is_empty() {
        wh.push(format!(
            "t.year = ANY(ARRAY[{}]::int[])",
            q.years
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    if let Some(s) = &q.name_starts_with {
        let n = bind(Bind::Str(format!("{}%", like_escape(s))));
        wh.push(format!("t.sort_name ILIKE ${n}"));
    }
    if let Some(s) = &q.name_starts_with_or_greater {
        let n = bind(Bind::Str(s.to_lowercase()));
        wh.push(format!("lower(t.sort_name) >= ${n}"));
    }
    if let Some(s) = &q.name_less_than {
        let n = bind(Bind::Str(s.to_lowercase()));
        wh.push(format!("lower(t.sort_name) < ${n}"));
    }
    if let Some(n) = q.index_number {
        wh.push(format!("coalesce(t.episode_number, t.season_number) = {n}"));
    }
    if let Some(n) = q.parent_index_number {
        wh.push(format!("p.season_number = {n}"));
    }

    let from_where = format!(
        "FROM titles t
         LEFT JOIN titles p ON p.id = t.parent_id
         LEFT JOIN titles g ON g.id = p.parent_id
         LEFT JOIN watch_state w ON w.profile_id = {profile} AND w.title_id = t.id
         LEFT JOIN user_favorites fav ON fav.profile_id = {profile} AND fav.title_id = t.id
         WHERE {}",
        wh.join(" AND ")
    );

    let mut order: Vec<String> = Vec::new();
    for (i, key) in q.sort_by.iter().enumerate() {
        let Some(expr) = sort_expr(key) else { continue };
        let desc = q.desc.get(i).or(q.desc.last()).copied().unwrap_or(false);
        order.push(format!(
            "{expr} {} NULLS LAST",
            if desc { "DESC" } else { "ASC" }
        ));
    }
    if order.is_empty() {
        match (scope, search_ids) {
            (_, Some(ids)) if !ids.is_empty() => order.push(format!("array_position(ARRAY[{}]::bigint[], t.id)", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","))),
            (Scope::Show(_), _) => order.push("coalesce(t.season_number, p.season_number), (t.kind = 'episode'), t.episode_number".into()),
            (Scope::Season(_), _) => order.push("t.episode_number".into()),
            _ => order.push("t.sort_name".into()),
        }
    }
    order.push("t.sort_name".into());
    order.push("t.id".into());
    Built {
        from_where,
        binds,
        order: order.join(", "),
    }
}

fn bind_all<'q, O>(
    mut q: sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    binds: &'q [Bind],
) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    for b in binds {
        q = match b {
            Bind::Str(s) => q.bind(s),
            Bind::Strs(v) => q.bind(v),
        };
    }
    q
}

/// Ids of the matching titles for the requested page, and the total before paging.
pub async fn run(
    pool: &PgPool,
    profile: i64,
    q: &ItemsQuery,
    scope: &Scope,
    catalog: &tachyon_catalog::Catalog,
) -> JfResult<(Vec<i64>, i64)> {
    let kinds = allowed_kinds(q, scope);
    if kinds.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let search_ids: Option<Vec<i64>> =
        match q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(term) => {
                let hits = catalog.search(term, 200).await?;
                if hits.is_empty() {
                    return Ok((Vec::new(), 0));
                }
                Some(hits.into_iter().map(|h| h.title.id.0).collect())
            }
            None => None,
        };
    let limits = crate::store::limits_for(pool, profile).await?;
    let built = build(q, scope, &kinds, profile, search_ids.as_deref(), &limits);
    let limit = q.limit.map(|l| l.min(5000));
    let sql = format!(
        "SELECT t.id {} ORDER BY {} OFFSET {} {}",
        built.from_where,
        built.order,
        q.start,
        limit.map(|l| format!("LIMIT {l}")).unwrap_or_default()
    );
    let ids: Vec<i64> = bind_all(sqlx::query_scalar(&sql), &built.binds)
        .fetch_all(pool)
        .await?;
    let total = if !q.total {
        q.start + ids.len() as i64
    } else if limit.is_none_or(|l| (ids.len() as i64) < l) && (q.start == 0 || !ids.is_empty()) {
        // The page reached the end: no second query needed.
        q.start + ids.len() as i64
    } else {
        let count_sql = format!("SELECT count(*) {}", built.from_where);
        bind_all(sqlx::query_scalar(&count_sql), &built.binds)
            .fetch_one(pool)
            .await?
    };
    Ok((ids, total))
}

/// One watched episode (or not) of a show, in watch order: `(id, played, last_played)`.
pub type EpState = (i64, bool, Option<DateTime<Utc>>);

/// The episode after the most recently watched one that is not played yet; `None` when the
/// series has nothing watched or the last watched episode is the final one.
pub fn next_after_last_watched(eps: &[EpState]) -> Option<i64> {
    let last = eps
        .iter()
        .enumerate()
        .filter(|(_, e)| e.1)
        .max_by_key(|(i, e)| (e.2, *i))
        .map(|(i, _)| i)?;
    eps[last + 1..].iter().find(|e| !e.1).map(|e| e.0)
}

/// Titles for `Shows/NextUp`: for each series the profile is watching, its next episode, most
/// recently watched series first.
pub async fn next_up(
    pool: &PgPool,
    profile: i64,
    series: Option<i64>,
    library: Option<i64>,
    limit: i64,
) -> JfResult<Vec<i64>> {
    let mut extra = String::new();
    if let Some(s) = series {
        extra += &format!(" AND sh.id = {s}");
    }
    if let Some(l) = library {
        extra += &format!(" AND sh.library_id = {l}");
    }
    let shows: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT sh.id FROM watch_state w
         JOIN titles e ON e.id = w.title_id AND e.kind = 'episode'
         JOIN titles se ON se.id = e.parent_id AND se.season_number > 0
         JOIN titles sh ON sh.id = se.parent_id
         WHERE w.profile_id = {profile} AND w.played {extra}
         GROUP BY sh.id ORDER BY max(w.last_played) DESC NULLS LAST, sh.id LIMIT {}",
        (limit * 3).clamp(1, 300)
    ))
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for show in shows {
        let eps: Vec<EpState> = sqlx::query_as(&format!(
            "SELECT e.id, coalesce(w.played, false), w.last_played
             FROM titles se JOIN titles e ON e.parent_id = se.id
             LEFT JOIN watch_state w ON w.profile_id = {profile} AND w.title_id = e.id
             WHERE se.parent_id = {show} AND se.season_number > 0
               AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
             ORDER BY se.season_number, e.episode_number"
        ))
        .fetch_all(pool)
        .await?;
        if let Some(n) = next_after_last_watched(&eps) {
            out.push(n);
            if out.len() as i64 >= limit {
                break;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(query: &str) -> ItemsQuery {
        ItemsQuery::from_params(&Params::parse(Some(query)))
    }

    #[test]
    fn parses_the_parameters_clients_send() {
        let it = q("UserId=x&ParentId=7463687900020000000000000000_0002&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=SortName,DateCreated&SortOrder=Ascending,Descending&StartIndex=40&Limit=20&Fields=Overview,MediaSources&Filters=IsUnplayed,IsFavorite&SearchTerm=big+buck&EnableTotalRecordCount=false&Genres=Action|Comedy&Years=1999,2005&MediaTypes=Video");
        assert!(it.parent.is_none(), "malformed guid is dropped");
        let it = q("ParentId=74636879000200000000000000000002&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=SortName,DateCreated&SortOrder=Ascending,Descending&StartIndex=40&Limit=20&Fields=Overview,MediaSources&Filters=IsUnplayed,IsFavorite&SearchTerm=big+buck&EnableTotalRecordCount=false&Genres=Action|Comedy&Years=1999,2005&MediaTypes=Video");
        assert_eq!(it.parent.map(ids::parse), Some(Some((IdKind::Library, 2))));
        assert!(it.recursive && !it.total);
        assert_eq!(it.include, ["movie", "series"]);
        assert_eq!(it.sort_by, ["sortname", "datecreated"]);
        assert_eq!(it.desc, [false, true]);
        assert_eq!((it.start, it.limit), (40, Some(20)));
        assert!(
            it.fields.contains("mediasources")
                && it.filters.contains("isunplayed")
                && it.filters.contains("isfavorite")
        );
        assert_eq!(it.search.as_deref(), Some("big buck"));
        assert_eq!(it.genres, ["Action", "Comedy"]);
        assert_eq!(it.years, [1999, 2005]);
        assert!(it.media_types.contains("video"));
    }

    #[test]
    fn defaults_and_nil_parent() {
        let it = q("parentId=00000000000000000000000000000000");
        assert!(
            it.parent.is_none() && !it.recursive && it.total && it.start == 0 && it.limit.is_none()
        );
        assert_eq!(
            q("seriesId=74636879000100000000000000000009")
                .parent
                .map(ids::parse),
            Some(Some((IdKind::Title, 9)))
        );
    }

    #[test]
    fn kinds_follow_scope_and_filters() {
        let all = ItemsQuery {
            recursive: true,
            ..Default::default()
        };
        assert_eq!(
            allowed_kinds(&all, &Scope::All),
            ["movie", "show", "season", "episode"]
        );
        assert_eq!(
            allowed_kinds(&ItemsQuery::default(), &Scope::Library(1)),
            ["movie", "show"]
        );
        assert_eq!(
            allowed_kinds(&ItemsQuery::default(), &Scope::Show(1)),
            ["season"]
        );
        assert_eq!(allowed_kinds(&all, &Scope::Show(1)), ["season", "episode"]);
        assert_eq!(
            allowed_kinds(&ItemsQuery::default(), &Scope::Season(1)),
            ["episode"]
        );
        let movies = ItemsQuery {
            recursive: true,
            include: vec!["movie".into()],
            ..Default::default()
        };
        assert_eq!(allowed_kinds(&movies, &Scope::Library(1)), ["movie"]);
        let boxsets = ItemsQuery {
            recursive: true,
            include: vec!["boxset".into()],
            ..Default::default()
        };
        assert!(
            allowed_kinds(&boxsets, &Scope::All).is_empty(),
            "types we do not have return nothing"
        );
        let audio = ItemsQuery {
            recursive: true,
            media_types: ["audio".to_owned()].into(),
            ..Default::default()
        };
        assert!(allowed_kinds(&audio, &Scope::All).is_empty());
        let no_eps = ItemsQuery {
            recursive: true,
            exclude: vec!["episode".into()],
            ..Default::default()
        };
        assert_eq!(
            allowed_kinds(&no_eps, &Scope::All),
            ["movie", "show", "season"]
        );
        assert!(
            allowed_kinds(&all, &Scope::Empty).is_empty()
                && allowed_kinds(&all, &Scope::Views).is_empty()
        );
    }

    #[test]
    fn sql_pieces() {
        let it = q("Recursive=true&SortBy=DatePlayed,Random,Bogus&SortOrder=Descending&Filters=IsResumable&Genres=Action&NameStartsWith=A_");
        let b = build(
            &it,
            &Scope::Library(2),
            &["movie"],
            7,
            None,
            &Default::default(),
        );
        assert!(b
            .from_where
            .contains("coalesce(t.library_id, p.library_id, g.library_id) = 2"));
        assert!(b.from_where.contains("w.profile_id = 7"));
        assert!(b.from_where.contains("w.position_ms > 0"));
        assert!(b.from_where.contains("?| $1::text[]") && b.from_where.contains("ILIKE $2"));
        assert!(
            b.order.starts_with(
                "w.last_played DESC NULLS LAST, random() DESC NULLS LAST, t.sort_name"
            ),
            "{}",
            b.order
        );
        assert_eq!(b.binds.len(), 2);
        // Default order inside a season is the episode number.
        let b = build(
            &ItemsQuery::default(),
            &Scope::Season(3),
            &["episode"],
            7,
            None,
            &Default::default(),
        );
        assert!(b.order.starts_with("t.episode_number"));
        let b = build(
            &ItemsQuery::default(),
            &Scope::All,
            &["movie"],
            7,
            Some(&[4, 2]),
            &Default::default(),
        );
        assert!(b.order.starts_with("array_position(ARRAY[4,2]"));
    }

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(like_escape("100%_a\\"), "100\\%\\_a\\\\");
    }

    #[test]
    fn next_up_rule() {
        let t = |m: i64| Some(Utc::now() - chrono::Duration::minutes(m));
        let eps = [
            (1, true, t(30)),
            (2, true, t(5)),
            (3, false, None),
            (4, false, None),
        ];
        assert_eq!(next_after_last_watched(&eps), Some(3));
        // Rewatched an early episode: still continue after the most recent one.
        let eps = [(1, true, t(1)), (2, true, t(100)), (3, false, None)];
        assert_eq!(next_after_last_watched(&eps), Some(3));
        // Last watched is the final episode: the series is done.
        assert_eq!(
            next_after_last_watched(&[(1, true, t(2)), (2, true, t(1))]),
            None
        );
        // Nothing watched: not in next up.
        assert_eq!(
            next_after_last_watched(&[(1, false, None), (2, false, None)]),
            None
        );
        // A gap: skip to the first unplayed after the last watched.
        let eps = [
            (1, true, t(9)),
            (2, false, None),
            (3, true, t(1)),
            (4, false, None),
        ];
        assert_eq!(next_after_last_watched(&eps), Some(4));
        assert_eq!(next_after_last_watched(&[]), None);
    }
}
