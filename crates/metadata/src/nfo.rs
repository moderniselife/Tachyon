//! Kodi-style `.nfo` files: `movie.nfo` / `<name>.nfo` next to a movie, `tvshow.nfo` in a show's
//! folder and `<episode>.nfo` next to an episode.
//!
//! What an NFO says wins over TMDB, and the fields it sets are locked so enrichment keeps them.
//! Real-world NFOs are messy (BOMs, bare `&`, HTML in the plot, a URL after the XML, several
//! `<episodedetails>` in one file, a lone TMDB or IMDb URL), so the parser takes what it can and
//! never fails: no usable data gives `None`.

#![allow(clippy::type_complexity, clippy::while_let_loop)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use quick_xml::events::Event;
use quick_xml::Reader;
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use tachyon_source::Source;

use crate::art::{self, ArtStore};
use crate::locks;

/// What the root element was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NfoKind {
    #[default]
    Movie,
    Show,
    Episode,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Nfo {
    pub kind: NfoKind,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub sort_title: Option<String>,
    pub year: Option<i32>,
    /// `premiered` / `aired` / `releasedate`, as written (`YYYY-MM-DD`).
    pub date: Option<String>,
    pub plot: Option<String>,
    pub tagline: Option<String>,
    /// Age rating without Kodi's `Rated ` or country prefix: `PG-13`.
    pub content_rating: Option<String>,
    pub genres: Vec<String>,
    pub studios: Vec<String>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub tvdb_id: Option<i64>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    /// Poster file named in the NFO (a path next to it; web URLs are ignored).
    pub poster_file: Option<String>,
    /// Fanart file named in the NFO.
    pub fanart_file: Option<String>,
}

impl Nfo {
    fn is_empty(&self) -> bool {
        *self
            == Nfo {
                kind: self.kind,
                ..Default::default()
            }
    }
}

/// The first NFO in `text`.
pub fn parse(text: &str) -> Option<Nfo> {
    parse_all(text).into_iter().next()
}

/// Every NFO in `text` (a multi-episode file holds several `<episodedetails>`).
pub fn parse_all(text: &str) -> Vec<Nfo> {
    let text = text.trim_start_matches('\u{feff}');
    let mut out = parse_xml(text);
    if out.is_empty() {
        // A bare TMDB / IMDb / TVDB link is a valid NFO for Kodi scrapers.
        if let Some(n) = parse_url_only(text) {
            out.push(n);
        }
    }
    out
}

fn parse_url_only(text: &str) -> Option<Nfo> {
    let mut n = Nfo::default();
    for token in text.split_whitespace() {
        let t = token.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric() && c != '/' && c != ':' && c != '.' && c != '-' && c != '_'
        });
        if let Some(rest) = t.split("themoviedb.org/").nth(1) {
            let mut parts = rest.split('/');
            let kind = parts.next().unwrap_or("");
            let id: Option<i64> = parts
                .next()
                .and_then(|s| s.split('-').next())
                .and_then(|s| s.parse().ok());
            if let Some(id) = id {
                n.tmdb_id = Some(id);
                n.kind = if kind == "tv" {
                    NfoKind::Show
                } else {
                    NfoKind::Movie
                };
            }
        } else if let Some(rest) = t.split("imdb.com/title/").nth(1) {
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if valid_imdb(&id) {
                n.imdb_id = Some(id);
            }
        } else if let Some(rest) = t.split("thetvdb.com/").nth(1) {
            if let Some(id) = rest
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
                .and_then(|s| s.parse().ok())
            {
                n.tvdb_id = Some(id);
                n.kind = NfoKind::Show;
            }
        }
    }
    (!n.is_empty()).then_some(n)
}

fn valid_imdb(s: &str) -> bool {
    s.len() >= 9 && s.starts_with("tt") && s[2..].chars().all(|c| c.is_ascii_digit())
}

fn clean(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// `Rated PG-13` and `US:PG-13` both give `PG-13`; `NR`, `Not Rated` and the like give nothing.
pub fn normalise_rating(raw: &str) -> Option<String> {
    let mut r = raw.trim();
    if let Some(rest) = r
        .strip_prefix("Rated ")
        .or_else(|| r.strip_prefix("rated "))
    {
        r = rest.trim();
    }
    if let Some((country, rating)) = r.split_once(':') {
        if country.len() == 2 && country.chars().all(|c| c.is_ascii_uppercase()) {
            r = rating.trim();
        }
    }
    let low = r.to_ascii_lowercase();
    if r.is_empty()
        || matches!(
            low.as_str(),
            "nr" | "not rated" | "unrated" | "n/a" | "none"
        )
    {
        return None;
    }
    Some(r.to_owned())
}

fn is_local_ref(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && !s.contains("://")
        && !s.starts_with('/')
        && !s.starts_with('\\')
        && !s.split(['/', '\\']).any(|p| p == "..")
        && !s.contains(':')
}

fn parse_xml(text: &str) -> Vec<Nfo> {
    let mut reader = Reader::from_str(text);
    {
        let c = reader.config_mut();
        c.check_end_names = false;
        c.allow_unmatched_ends = true;
        c.trim_text(false);
    }
    let mut out: Vec<Nfo> = Vec::new();
    let mut cur: Option<Nfo> = None;
    let mut path: Vec<String> = Vec::new();
    // Text of the child of the root being read, with the attributes of its start tag.
    let mut field: Option<(String, Vec<(String, String)>, String)> = None;
    let mut fanart_thumb = String::new();

    loop {
        let ev = match reader.read_event() {
            Ok(ev) => ev,
            // Broken XML: keep what was read so far.
            Err(_) => break,
        };
        match ev {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if path.is_empty() {
                    let kind = match name.as_str() {
                        "movie" => Some(NfoKind::Movie),
                        "tvshow" => Some(NfoKind::Show),
                        "episodedetails" => Some(NfoKind::Episode),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        cur = Some(Nfo {
                            kind,
                            ..Default::default()
                        });
                    }
                } else if path.len() == 1 && cur.is_some() {
                    let attrs = e
                        .attributes()
                        .flatten()
                        .map(|a| {
                            (
                                String::from_utf8_lossy(a.key.local_name().as_ref())
                                    .to_ascii_lowercase(),
                                a.unescape_value()
                                    .map(|v| v.into_owned())
                                    .unwrap_or_default(),
                            )
                        })
                        .collect();
                    field = Some((name.clone(), attrs, String::new()));
                } else if name == "br" {
                    if let Some((_, _, buf)) = field.as_mut() {
                        buf.push('\n');
                    }
                } else if path.len() == 2 && path[1] == "fanart" && name == "thumb" {
                    fanart_thumb.clear();
                }
                path.push(name);
            }
            Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "br" {
                    if let Some((_, _, buf)) = field.as_mut() {
                        buf.push('\n');
                    }
                }
            }
            Event::Text(t) => {
                let s = t
                    .unescape()
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| String::from_utf8_lossy(&t).into_owned());
                push_text(&mut field, &mut fanart_thumb, &path, &s);
            }
            Event::CData(c) => {
                let s = String::from_utf8_lossy(&c).into_owned();
                push_text(&mut field, &mut fanart_thumb, &path, &s);
            }
            Event::End(_) => {
                let closed = path.pop();
                if path.len() == 2 && path[1] == "fanart" && closed.as_deref() == Some("thumb") {
                    if let Some(n) = cur.as_mut() {
                        if n.fanart_file.is_none() && is_local_ref(&fanart_thumb) {
                            n.fanart_file = clean(&fanart_thumb);
                        }
                    }
                }
                if path.len() == 1 {
                    if let (Some(n), Some((name, attrs, buf))) = (cur.as_mut(), field.take()) {
                        apply_field(n, &name, &attrs, &buf);
                    }
                } else if path.is_empty() {
                    if let Some(n) = cur.take() {
                        if !n.is_empty() {
                            out.push(n);
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // The file ended inside the root: keep it.
    if let Some(n) = cur.take() {
        if let Some((name, attrs, buf)) = field.take() {
            let mut n = n;
            apply_field(&mut n, &name, &attrs, &buf);
            if !n.is_empty() {
                out.push(n);
            }
        } else if !n.is_empty() {
            out.push(n);
        }
    }
    out
}

fn push_text(
    field: &mut Option<(String, Vec<(String, String)>, String)>,
    fanart: &mut String,
    path: &[String],
    s: &str,
) {
    if path.len() == 2 && path[1] == "fanart" {
        return;
    }
    if path.len() == 3 && path[1] == "fanart" && path[2] == "thumb" {
        fanart.push_str(s);
        return;
    }
    // Only the text of the child itself; nested elements (actor/name) are not fields.
    if path.len() == 2 {
        if let Some((_, _, buf)) = field.as_mut() {
            buf.push_str(s);
        }
    }
}

fn apply_field(n: &mut Nfo, name: &str, attrs: &[(String, String)], text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let attr = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
    let int = || text.parse::<i64>().ok();
    match name {
        "title" => n.title = n.title.take().or_else(|| clean(text)),
        "originaltitle" => n.original_title = clean(text),
        "sorttitle" => n.sort_title = clean(text),
        "year" => {
            n.year = int()
                .map(|y| y as i32)
                .filter(|y| (1850..=2200).contains(y))
        }
        "premiered" | "releasedate" | "aired" | "release" => {
            if n.date.is_none() && text.len() >= 4 && text[..4].chars().all(|c| c.is_ascii_digit())
            {
                n.date = Some(text.chars().take(10).collect());
            }
        }
        "plot" => n.plot = Some(text.to_owned()),
        "outline" => {
            if n.plot.is_none() {
                n.plot = Some(text.to_owned());
            }
        }
        "tagline" => n.tagline = clean(text),
        "mpaa" | "certification" | "contentrating" => {
            if n.content_rating.is_none() {
                n.content_rating = normalise_rating(text);
            }
        }
        "genre" => {
            for g in text.split(['/', ',', '|']).filter_map(clean) {
                if !n.genres.iter().any(|x| x.eq_ignore_ascii_case(&g)) {
                    n.genres.push(g);
                }
            }
        }
        "studio" => {
            if let Some(s) = clean(text) {
                if !n.studios.contains(&s) {
                    n.studios.push(s);
                }
            }
        }
        "uniqueid" => match attr("type").map(str::to_ascii_lowercase).as_deref() {
            Some("tmdb") | Some("themoviedb") => n.tmdb_id = n.tmdb_id.or_else(int),
            Some("imdb") if valid_imdb(text) => {
                n.imdb_id = n.imdb_id.take().or_else(|| Some(text.to_owned()))
            }
            Some("tvdb") | Some("thetvdb") => n.tvdb_id = n.tvdb_id.or_else(int),
            _ => {}
        },
        "tmdbid" | "tmdb" => n.tmdb_id = n.tmdb_id.or_else(int),
        "imdbid" | "imdb" if valid_imdb(text) => {
            n.imdb_id = n.imdb_id.take().or_else(|| Some(text.to_owned()))
        }
        "tvdbid" | "tvdb" => n.tvdb_id = n.tvdb_id.or_else(int),
        // Legacy `<id>`: IMDb for movies, TVDB for shows.
        "id" => {
            if valid_imdb(text) {
                n.imdb_id = n.imdb_id.take().or_else(|| Some(text.to_owned()));
            } else if n.kind == NfoKind::Show {
                n.tvdb_id = n.tvdb_id.or_else(int);
            }
        }
        "season" => n.season = int().map(|v| v as i32),
        "episode" => n.episode = int().map(|v| v as i32),
        "thumb" => {
            let aspect = attr("aspect").unwrap_or("poster");
            // Season posters (`type="season"`) and web URLs are not ours to use here.
            if n.poster_file.is_none()
                && matches!(aspect, "poster" | "")
                && attr("type") != Some("season")
                && is_local_ref(text)
            {
                n.poster_file = clean(text);
            }
        }
        _ => {}
    }
}

// ---- importer ---------------------------------------------------------------------------

/// How much of an NFO is read.
const MAX_NFO: usize = 512 * 1024;
const MAX_IMAGE: usize = 12 * 1024 * 1024;

type Lookup = dyn Fn(&str) -> Option<Arc<Source>> + Send + Sync;

/// Reads NFO files from the sources and applies them to titles.
#[derive(Clone)]
pub struct NfoImporter {
    pool: PgPool,
    art: ArtStore,
    sources: Arc<Lookup>,
}

/// What reading a title's NFO did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NfoResult {
    /// An NFO was found and read.
    pub found: bool,
    /// Fields it set (and locked).
    pub fields: Vec<String>,
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Where a movie's NFO may be, best first: `<file>.nfo` then `movie.nfo`.
pub fn movie_candidates(file_path: &str) -> Vec<String> {
    let dir = dir_of(file_path);
    let name = file_path.rsplit('/').next().unwrap_or(file_path);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    vec![join(dir, &format!("{stem}.nfo")), join(dir, "movie.nfo")]
}

/// Where a show's `tvshow.nfo` may be for an episode file: its folder, or the one above.
pub fn show_candidates(file_path: &str) -> Vec<String> {
    let dir = dir_of(file_path);
    let up = dir_of(dir);
    let mut v = vec![join(dir, "tvshow.nfo")];
    if up != dir || !dir.is_empty() {
        v.push(join(up, "tvshow.nfo"));
    }
    v.dedup();
    v
}

pub fn episode_candidate(file_path: &str) -> String {
    let dir = dir_of(file_path);
    let name = file_path.rsplit('/').next().unwrap_or(file_path);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    join(dir, &format!("{stem}.nfo"))
}

impl NfoImporter {
    pub fn new(pool: PgPool, art: ArtStore, sources: HashMap<String, Arc<Source>>) -> Self {
        Self {
            pool,
            art,
            sources: Arc::new(move |n| sources.get(n).cloned()),
        }
    }

    /// With a lookup of live sources by name (the API asks the server hooks).
    pub fn with_lookup(
        pool: PgPool,
        art: ArtStore,
        lookup: impl Fn(&str) -> Option<Arc<Source>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            pool,
            art,
            sources: Arc::new(lookup),
        }
    }

    async fn read_text(&self, source: &str, path: &str) -> Option<String> {
        let src = (self.sources)(source)?;
        let bytes = tokio::time::timeout(Duration::from_secs(20), src.read(path, 0, MAX_NFO))
            .await
            .ok()?
            .ok()?;
        if bytes.is_empty() {
            return None;
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn read_image(&self, source: &str, dir: &str, name: &str) -> Option<String> {
        let src = (self.sources)(source)?;
        let path = join(dir, name.trim().replace('\\', "/").trim_start_matches("./"));
        let bytes = tokio::time::timeout(Duration::from_secs(30), src.read(&path, 0, MAX_IMAGE))
            .await
            .ok()?
            .ok()?;
        self.art.put(&bytes).await.ok().map(|k| art::url_for(&k))
    }

    /// Up to three available files of a movie, or of the episodes of a show: `(source, path)`.
    async fn files_of(&self, id: i64, kind: &str) -> Result<Vec<(String, String)>, sqlx::Error> {
        let sql = if kind == "show" {
            "SELECT s.name, f.path FROM titles se JOIN titles e ON e.parent_id = se.id
             JOIN files f ON f.title_id = e.id AND f.state = 'available' JOIN sources s ON s.id = f.source_id
             WHERE se.parent_id = $1 ORDER BY e.id LIMIT 3"
        } else {
            "SELECT s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id
             WHERE f.title_id = $1 AND f.state = 'available' ORDER BY f.size DESC LIMIT 3"
        };
        sqlx::query_as(sql).bind(id).fetch_all(&self.pool).await
    }

    /// Titles whose NFO has not been looked for: movies and shows, and the episodes of shows that
    /// have a `tvshow.nfo`. Movies and shows come from a small index of the unchecked ones, and
    /// episodes are reached from the few shows with an NFO, rather than looking at every one of
    /// the (hundreds of thousands of) episodes that are never checked.
    pub async fn pending(&self, limit: i64, exclude: &[i64]) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT id FROM (
               (SELECT t.id, false AS ep, t.added_at FROM titles t
                 WHERE t.kind IN ('movie', 'show') AND NOT (t.metadata ? 'nfoCheckedAt')
                   AND t.id <> ALL($2)
                 ORDER BY t.added_at DESC, t.id DESC LIMIT $1)
               UNION ALL
               (SELECT t.id, true, t.added_at FROM titles sh
                  JOIN titles se ON se.parent_id = sh.id
                  JOIN titles t ON t.parent_id = se.id AND t.kind = 'episode'
                 WHERE sh.kind = 'show' AND sh.metadata->>'nfo' = 'true'
                   AND NOT (t.metadata ? 'nfoCheckedAt') AND t.id <> ALL($2)
                 ORDER BY t.added_at DESC, t.id DESC LIMIT $1)
             ) x
             ORDER BY ep, added_at DESC, id DESC LIMIT $1",
        )
        .bind(limit)
        .bind(exclude)
        .fetch_all(&self.pool)
        .await
    }

    /// Read and apply the NFO of one title (a movie, show or episode).
    pub async fn import_title(&self, id: i64) -> Result<NfoResult, sqlx::Error> {
        let row: Option<(String, Value, Vec<String>, Option<i32>)> = sqlx::query_as(
            "SELECT kind, metadata, locked_fields, episode_number FROM titles WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((kind, metadata, locked, ep_no)) = row else {
            return Ok(NfoResult::default());
        };
        let files = match kind.as_str() {
            "movie" | "show" => self.files_of(id, &kind).await?,
            "episode" => self.files_of_episode(id).await?,
            _ => Vec::new(),
        };
        let mut found: Option<(Nfo, String, String)> = None;
        'outer: for (source, path) in &files {
            let candidates = match kind.as_str() {
                "movie" => movie_candidates(path),
                "show" => show_candidates(path),
                _ => vec![episode_candidate(path)],
            };
            for c in candidates {
                let Some(text) = self.read_text(source, &c).await else {
                    continue;
                };
                let all = parse_all(&text);
                let pick = if kind == "episode" {
                    all.iter()
                        .find(|n| ep_no.is_some() && n.episode == ep_no)
                        .or(all.first())
                        .cloned()
                } else {
                    all.into_iter().next()
                };
                if let Some(n) = pick {
                    found = Some((n, source.clone(), c));
                    break 'outer;
                }
            }
        }
        let mut result = NfoResult::default();
        if let Some((nfo, source, nfo_path)) = found {
            result = self
                .apply(
                    id,
                    &kind,
                    &metadata,
                    &locked,
                    &nfo,
                    &source,
                    dir_of(&nfo_path),
                )
                .await?;
            if kind == "show" {
                sqlx::query("UPDATE titles SET metadata = metadata || '{\"nfo\": true}'::jsonb WHERE id = $1").bind(id).execute(&self.pool).await?;
            }
        }
        sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('nfoCheckedAt', now()) WHERE id = $1").bind(id).execute(&self.pool).await?;
        Ok(result)
    }

    async fn files_of_episode(&self, id: i64) -> Result<Vec<(String, String)>, sqlx::Error> {
        sqlx::query_as("SELECT s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id WHERE f.title_id = $1 AND f.state = 'available' ORDER BY f.size DESC LIMIT 2").bind(id).fetch_all(&self.pool).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn apply(
        &self,
        id: i64,
        kind: &str,
        metadata: &Value,
        locked: &[String],
        nfo: &Nfo,
        source: &str,
        nfo_dir: &str,
    ) -> Result<NfoResult, sqlx::Error> {
        let before: Vec<String> = metadata
            .get("nfoFields")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        // A field an admin edited by hand stays theirs; one this importer locked earlier may be refreshed.
        let writable = |f: &str| !locks::is_locked(locked, f) || before.iter().any(|b| b == f);
        let is_episode = kind == "episode";
        let mut fields: Vec<&str> = Vec::new();
        let mut set = Map::new();
        let (mut name, mut sort, mut year, mut overview, mut air, mut tmdb, mut imdb, mut tvdb): (
            Option<String>,
            Option<String>,
            Option<i32>,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<i64>,
        ) = Default::default();
        if let Some(t) = nfo.title.clone().filter(|_| writable("title")) {
            name = Some(t);
            fields.push("title");
        }
        if let Some(s) = nfo
            .sort_title
            .clone()
            .filter(|_| writable("sortTitle") && !is_episode)
        {
            sort = Some(s.to_lowercase());
            fields.push("sortTitle");
        }
        if let Some(y) = nfo
            .year
            .or_else(|| nfo.date.as_deref().and_then(|d| d[..4].parse().ok()))
            .filter(|_| writable("year") && !is_episode)
        {
            year = Some(y);
            fields.push("year");
        }
        if let Some(p) = nfo.plot.clone().filter(|_| writable("overview")) {
            overview = Some(p);
            fields.push("overview");
        }
        if is_episode {
            air = nfo.date.clone();
        }
        if !is_episode {
            if let Some(o) = nfo
                .original_title
                .clone()
                .filter(|_| writable("originalTitle"))
            {
                set.insert("originalTitle".into(), json!(o));
                fields.push("originalTitle");
            }
            if let Some(t) = nfo.tagline.clone().filter(|_| writable("tagline")) {
                set.insert("tagline".into(), json!(t));
                fields.push("tagline");
            }
            if let Some(r) = nfo
                .content_rating
                .clone()
                .filter(|_| writable("contentRating"))
            {
                set.insert("contentRating".into(), json!(r));
                fields.push("contentRating");
            }
            if !nfo.genres.is_empty() && writable("genres") {
                set.insert("genres".into(), json!(nfo.genres));
                fields.push("genres");
            }
            if !nfo.studios.is_empty() && writable("studios") {
                set.insert("studios".into(), json!(nfo.studios));
                fields.push("studios");
            }
            tmdb = nfo.tmdb_id.filter(|_| writable("tmdbId"));
            imdb = nfo.imdb_id.clone().filter(|_| writable("imdbId"));
            tvdb = nfo.tvdb_id.filter(|_| writable("tvdbId"));
            if tmdb.is_some() {
                fields.push("tmdbId");
            }
            if imdb.is_some() {
                fields.push("imdbId");
            }
            if tvdb.is_some() {
                fields.push("tvdbId");
            }
        }
        // A TMDB id from the NFO that is not the title's current one: start the match over from it.
        let owner_clash = match tmdb {
            Some(t) => sqlx::query_scalar::<_, i64>(
                "SELECT id FROM titles WHERE kind = $1 AND tmdb_id = $2 AND id <> $3",
            )
            .bind(kind)
            .bind(t)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .is_some(),
            None => false,
        };
        if owner_clash {
            tracing::warn!(
                "nfo of title {id}: tmdb {} belongs to another {kind}; not using it",
                tmdb.unwrap_or_default()
            );
            tmdb = None;
            fields.retain(|f| *f != "tmdbId");
        }
        if let Some(t) = tmdb {
            let current: Option<i64> =
                sqlx::query_scalar("SELECT tmdb_id FROM titles WHERE id = $1")
                    .bind(id)
                    .fetch_one(&self.pool)
                    .await?;
            if current != Some(t) {
                crate::enrich::retarget(&self.pool, id, t).await?;
            }
            set.insert("tmdbId".into(), json!(t));
        }
        // Local artwork named in the NFO.
        let poster_slot = if is_episode { "thumb" } else { "poster" };
        if writable("poster") {
            if let Some(f) = &nfo.poster_file {
                if let Some(url) = self.read_image(source, nfo_dir, f).await {
                    set.insert(poster_slot.into(), json!(url));
                    fields.push("poster");
                }
            }
        }
        if !is_episode && writable("backdrop") {
            if let Some(f) = &nfo.fanart_file {
                if let Some(url) = self.read_image(source, nfo_dir, f).await {
                    set.insert("backdrop".into(), json!(url));
                    fields.push("backdrop");
                }
            }
        }
        let mut all_fields: Vec<String> = before.clone();
        for f in &fields {
            if !all_fields.iter().any(|x| x == f) {
                all_fields.push((*f).to_owned());
            }
        }
        set.insert("nfoFields".into(), json!(all_fields));
        set.insert("nfoAt".into(), json!(chrono::Utc::now().to_rfc3339()));
        let new_sort = name
            .as_deref()
            .filter(|_| sort.is_none() && !locks::is_locked(locked, "sortTitle"))
            .map(tachyon_catalog::sort_name_of)
            .or(sort);
        sqlx::query(
            "UPDATE titles SET
                 name = COALESCE($2, name),
                 sort_name = COALESCE($3, sort_name),
                 match_year = CASE WHEN $4::int IS NOT NULL THEN COALESCE(match_year, coalesce(year, 0)) ELSE match_year END,
                 year = COALESCE($4, year),
                 overview = COALESCE($5, overview),
                 air_date = COALESCE($6::date, air_date),
                 tmdb_id = COALESCE($7, tmdb_id),
                 imdb_id = COALESCE($8, imdb_id),
                 tvdb_id = COALESCE($9, tvdb_id),
                 locked_fields = ARRAY(SELECT DISTINCT unnest(locked_fields || $10::text[])),
                 metadata = metadata || $11::jsonb,
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .bind(&name)
        .bind(&new_sort)
        .bind(year)
        .bind(&overview)
        .bind(&air)
        .bind(tmdb)
        .bind(&imdb)
        .bind(tvdb)
        .bind(fields.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .bind(Value::Object(set))
        .execute(&self.pool)
        .await?;
        Ok(NfoResult {
            found: true,
            fields: fields.iter().map(|s| s.to_string()).collect(),
        })
    }

    /// One round: read the NFO of up to `batch` pending titles. Returns how many were handled.
    pub async fn run_once(&self, batch: i64, failed: &mut Vec<i64>) -> Result<usize, sqlx::Error> {
        let ids = self.pending(batch, failed).await?;
        for &id in &ids {
            match self.import_title(id).await {
                Ok(r) if r.found => tracing::debug!("nfo applied to title {id}: {:?}", r.fields),
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("nfo for title {id}: {e}");
                    failed.push(id);
                }
            }
        }
        Ok(ids.len())
    }

    /// Run until the task is dropped: a few titles at a time, so slow sources are not hammered.
    pub async fn run_forever(self) {
        let mut failed: Vec<i64> = Vec::new();
        loop {
            match self.run_once(10, &mut failed).await {
                Ok(0) => {
                    failed.clear();
                    tokio::time::sleep(Duration::from_secs(120)).await;
                }
                Ok(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                Err(e) => {
                    tracing::warn!("nfo importer: {e}");
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIE: &str = r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>
<movie>
  <title>The Matrix</title>
  <originaltitle>The Matrix</originaltitle>
  <sorttitle>Matrix 1</sorttitle>
  <year>1999</year>
  <plot>A computer hacker learns about the true nature of reality &amp; his role in the war.&lt;br/&gt;Second line.</plot>
  <tagline>Welcome to the Real World.</tagline>
  <mpaa>Rated R</mpaa>
  <genre>Action</genre>
  <genre>Science Fiction</genre>
  <studio>Warner Bros.</studio>
  <thumb aspect="poster" preview="https://image.tmdb.org/t/p/w185/p.jpg">https://image.tmdb.org/t/p/original/p.jpg</thumb>
  <thumb aspect="landscape">landscape.jpg</thumb>
  <fanart><thumb preview="x">fanart.jpg</thumb></fanart>
  <uniqueid type="imdb" default="true">tt0133093</uniqueid>
  <uniqueid type="tmdb">603</uniqueid>
  <actor><name>Keanu Reeves</name><role>Neo</role><thumb>https://x/y.jpg</thumb></actor>
</movie>
"#;

    #[test]
    fn parses_a_kodi_movie_nfo() {
        let n = parse(MOVIE).unwrap();
        assert_eq!(n.kind, NfoKind::Movie);
        assert_eq!(n.title.as_deref(), Some("The Matrix"));
        assert_eq!(n.sort_title.as_deref(), Some("Matrix 1"));
        assert_eq!(n.year, Some(1999));
        assert!(n
            .plot
            .as_deref()
            .unwrap()
            .starts_with("A computer hacker learns about the true nature of reality & his role"));
        assert_eq!(n.tagline.as_deref(), Some("Welcome to the Real World."));
        assert_eq!(n.content_rating.as_deref(), Some("R"));
        assert_eq!(n.genres, vec!["Action", "Science Fiction"]);
        assert_eq!(n.studios, vec!["Warner Bros."]);
        assert_eq!(n.tmdb_id, Some(603));
        assert_eq!(n.imdb_id.as_deref(), Some("tt0133093"));
        // web URLs and non-poster thumbs are ignored; a local fanart file is kept
        assert_eq!(n.poster_file, None);
        assert_eq!(n.fanart_file.as_deref(), Some("fanart.jpg"));
    }

    #[test]
    fn local_poster_file_is_kept_and_actor_thumbs_are_not() {
        let n = parse("<movie><title>X</title><thumb aspect=\"poster\">poster.jpg</thumb><actor><name>A</name><thumb>face.jpg</thumb></actor></movie>").unwrap();
        assert_eq!(n.poster_file.as_deref(), Some("poster.jpg"));
        assert_eq!(n.title.as_deref(), Some("X"));
    }

    #[test]
    fn parses_tvshow_nfo_with_legacy_and_new_ids() {
        let n = parse("\u{feff}<tvshow><title>Severance</title><showtitle>Severance</showtitle><year>2022</year><premiered>2022-02-18</premiered><plot>Mark leads a team.</plot><mpaa>US:TV-MA</mpaa><genre>Drama / Sci-Fi &amp; Fantasy</genre><id>371980</id><uniqueid type=\"tmdb\" default=\"true\">95396</uniqueid></tvshow>").unwrap();
        assert_eq!(n.kind, NfoKind::Show);
        assert_eq!(n.tmdb_id, Some(95396));
        assert_eq!(n.tvdb_id, Some(371980));
        assert_eq!(n.content_rating.as_deref(), Some("TV-MA"));
        assert_eq!(n.genres, vec!["Drama", "Sci-Fi & Fantasy"]);
        assert_eq!(n.date.as_deref(), Some("2022-02-18"));
    }

    #[test]
    fn parses_episode_nfos_including_multi_episode_files() {
        let two = "<episodedetails><title>Pilot</title><season>1</season><episode>1</episode><plot>One.</plot><aired>2011-04-17</aired></episodedetails>\n<episodedetails><title>Two</title><season>1</season><episode>2</episode></episodedetails>";
        let all = parse_all(two);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].episode, Some(1));
        assert_eq!(all[1].title.as_deref(), Some("Two"));
        assert_eq!(all[0].date.as_deref(), Some("2011-04-17"));
    }

    #[test]
    fn tolerates_messy_files() {
        // bare ampersand, unclosed tag, url after the xml, CDATA, stray html
        let n = parse("<movie><title>Tom & Jerry</title><plot><![CDATA[Cat <b>and</b> mouse]]></plot><year>1992</year></movie>\nhttps://www.themoviedb.org/movie/9566-tom-and-jerry").unwrap();
        assert_eq!(n.title.as_deref(), Some("Tom & Jerry"));
        assert_eq!(n.plot.as_deref(), Some("Cat <b>and</b> mouse"));
        let truncated = parse("<movie><title>Half</title><year>2001</year><plot>Cut o").unwrap();
        assert_eq!(truncated.title.as_deref(), Some("Half"));
        assert_eq!(truncated.year, Some(2001));
        assert!(parse("").is_none());
        assert!(parse("not an nfo").is_none());
        assert!(parse("<html><body>404</body></html>").is_none());
    }

    #[test]
    fn a_bare_url_is_an_nfo() {
        let n = parse("https://www.themoviedb.org/movie/603-the-matrix\n").unwrap();
        assert_eq!((n.tmdb_id, n.kind), (Some(603), NfoKind::Movie));
        let n = parse("https://www.themoviedb.org/tv/95396-severance").unwrap();
        assert_eq!((n.tmdb_id, n.kind), (Some(95396), NfoKind::Show));
        let n = parse("https://www.imdb.com/title/tt0133093/").unwrap();
        assert_eq!(n.imdb_id.as_deref(), Some("tt0133093"));
    }

    #[test]
    fn ratings_normalise() {
        assert_eq!(normalise_rating("Rated PG-13").as_deref(), Some("PG-13"));
        assert_eq!(normalise_rating("AU:MA15+").as_deref(), Some("MA15+"));
        assert_eq!(normalise_rating("TV-14").as_deref(), Some("TV-14"));
        assert_eq!(normalise_rating("Not Rated"), None);
        assert_eq!(normalise_rating(""), None);
    }

    #[test]
    fn candidate_paths() {
        assert_eq!(
            movie_candidates("Movies/Heat (1995)/Heat.1995.1080p.mkv"),
            vec![
                "Movies/Heat (1995)/Heat.1995.1080p.nfo",
                "Movies/Heat (1995)/movie.nfo"
            ]
        );
        assert_eq!(movie_candidates("heat.mkv"), vec!["heat.nfo", "movie.nfo"]);
        assert_eq!(
            show_candidates("Shows/Severance/Season 1/S01E01.mkv"),
            vec![
                "Shows/Severance/Season 1/tvshow.nfo",
                "Shows/Severance/tvshow.nfo"
            ]
        );
        assert_eq!(
            episode_candidate("Shows/S/Season 1/S01E01.mkv"),
            "Shows/S/Season 1/S01E01.nfo"
        );
    }

    #[test]
    fn local_refs_must_stay_inside_the_folder() {
        assert!(is_local_ref("poster.jpg") && is_local_ref("extra/poster.jpg"));
        assert!(
            !is_local_ref("../poster.jpg")
                && !is_local_ref("/etc/passwd")
                && !is_local_ref("http://x/p.jpg")
                && !is_local_ref("C:\\p.jpg")
        );
    }
}
