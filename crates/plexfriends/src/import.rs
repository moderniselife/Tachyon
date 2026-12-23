//! Importing a friend server's catalog: sections page by page (modest pages, a pause between them,
//! one server at a time), matched to your titles by TMDB / IMDb / TVDB ids, or added as titles
//! marked as a friend's. Incremental by default; a whole-catalog rescan at most once a day.

use std::collections::HashMap;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use serde_json::json;
use tachyon_catalog::{FileId, LibraryId, LibraryKind, NewTitle, StreamInfo, StreamKind, TitleId};
use tachyon_metadata::plex::{ExternalIds, Item, TYPE_EPISODE, TYPE_MOVIE, TYPE_SHOW};

use crate::client::{part_of, FriendClient};
use crate::manager::{FriendError, LibraryRow, PlexFriends, ServerRow};
use crate::settings::{FriendTitles, Options};

pub const FRIENDS_LIBRARY: &str = "From friends";

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportStats {
    pub items: u64,
    /// Attached as another way to watch a title you already have.
    pub attached: u64,
    /// New titles marked as a friend's.
    pub created: u64,
    pub skipped: u64,
    pub removed: u64,
    pub full: bool,
}

impl std::ops::AddAssign for ImportStats {
    fn add_assign(&mut self, o: Self) {
        self.items += o.items;
        self.attached += o.attached;
        self.created += o.created;
        self.skipped += o.skipped;
        self.removed += o.removed;
        self.full |= o.full;
    }
}

/// Plex `videoCodec` to the release parser's spelling (what `file_quality` reads).
fn release_codec(c: &str) -> Option<&'static str> {
    match c.to_ascii_lowercase().as_str() {
        "h264" | "avc" => Some("H264"),
        "hevc" | "h265" => Some("H265"),
        "av1" => Some("Av1"),
        "vp9" => Some("Vp9"),
        "mpeg2video" | "mpeg2" => Some("Mpeg2"),
        "vc1" => Some("Vc1"),
        _ => None,
    }
}

/// The file row of an item: its path on the source, size, and what is known of its tracks.
pub(crate) struct FileInfo {
    pub path: String,
    pub size: i64,
    pub duration_ms: i64,
    pub container: String,
    pub release: serde_json::Value,
    pub streams: Vec<StreamInfo>,
}

pub(crate) fn file_info(item: &Item) -> Option<FileInfo> {
    let (path, media, part) = part_of(item)?;
    let height = media.height.or_else(|| {
        media
            .video_resolution
            .as_deref()
            .and_then(|r| r.trim_end_matches('p').parse().ok())
    });
    let mut release = json!({});
    if let Some(h) = height.filter(|h| *h > 0) {
        release["resolution"] = json!(h);
    }
    if let Some(c) = media.video_codec.as_deref().and_then(release_codec) {
        release["video_codec"] = json!(c);
    }
    let mut streams = Vec::new();
    if media.video_codec.is_some() || media.width.is_some() {
        streams.push(StreamInfo {
            idx: 0,
            kind: StreamKind::Video,
            codec: media.video_codec.clone(),
            language: None,
            channels: None,
            bitrate: media.bitrate.map(|k| k * 1000),
            width: media.width,
            height: media.height,
            hdr: None,
            is_default: true,
            pix_fmt: None,
        });
    }
    if media.audio_codec.is_some() {
        streams.push(StreamInfo {
            idx: 1,
            kind: StreamKind::Audio,
            codec: media.audio_codec.clone(),
            language: None,
            channels: media.audio_channels,
            bitrate: None,
            width: None,
            height: None,
            hdr: None,
            is_default: true,
            pix_fmt: None,
        });
    }
    Some(FileInfo {
        path,
        size: part.size.unwrap_or(0).max(0),
        duration_ms: part
            .duration
            .or(media.duration)
            .or(item.duration)
            .unwrap_or(0)
            .max(0),
        container: part
            .container
            .clone()
            .or_else(|| media.container.clone())
            .unwrap_or_default(),
        release,
        streams,
    })
}

struct Ctx<'a> {
    f: &'a PlexFriends,
    server: &'a ServerRow,
    source_id: tachyon_catalog::SourceId,
    section: &'a str,
    mode: FriendTitles,
    friends_lib: Option<LibraryId>,
}

impl PlexFriends {
    /// Imports every server that has libraries picked and is not being imported already.
    pub async fn import_due(&self) {
        let Ok(servers) = self.servers().await else {
            return;
        };
        for s in servers.into_iter().filter(|s| s.enabled) {
            let Ok(libs) = self.libraries(Some(&s.machine_id)).await else {
                continue;
            };
            if libs.iter().any(|l| l.enabled) {
                if let Err(e) = self.import_server(&s.machine_id).await {
                    tracing::warn!(server = %s.name, "friend import: {e}");
                }
            }
        }
    }

    /// Imports the picked libraries of one server. Library by library, one request at a time.
    pub async fn import_server(&self, machine_id: &str) -> Result<ImportStats, FriendError> {
        if !self.begin_import(machine_id) {
            return Err(FriendError::Other(
                "an import from this server is already running".into(),
            ));
        }
        let r = self.import_inner(machine_id).await;
        self.end_import(machine_id);
        let (err, count): (Option<String>, Option<i64>) = match &r {
            Ok(_) => (
                None,
                sqlx::query_scalar(
                    "SELECT count(*) FROM plex_remote_items WHERE machine_id = $1 AND file_id > 0",
                )
                .bind(machine_id)
                .fetch_one(&self.pool)
                .await
                .ok(),
            ),
            Err(e) => (Some(e.to_string()), None),
        };
        sqlx::query("UPDATE plex_servers SET import_error = $2, last_import_at = now(), items_imported = coalesce($3::int, items_imported) WHERE machine_id = $1").bind(machine_id).bind(err).bind(count).execute(&self.pool).await?;
        r
    }

    async fn import_inner(&self, machine_id: &str) -> Result<ImportStats, FriendError> {
        let server = self.server(machine_id).await?;
        if !server.enabled {
            return Err(FriendError::NotEnabled(server.name));
        }
        let client = self.playable_client(machine_id).await?;
        let opts = self.options().await?;
        let (source_id, _) = self.ensure_source(&server).await?;
        let server = self.server(machine_id).await?;
        self.rebuild_source(&server).await;
        // sections may have changed since the admin looked
        let _ = self.sync_libraries(machine_id).await;
        let mut total = ImportStats::default();
        for lib in self
            .libraries(Some(machine_id))
            .await?
            .into_iter()
            .filter(|l| l.enabled)
        {
            total += self
                .import_library(&client, &server, source_id, &lib, &opts)
                .await?;
        }
        Ok(total)
    }

    async fn friends_library(
        &self,
        mode: FriendTitles,
        kind: &str,
    ) -> Result<Option<LibraryId>, FriendError> {
        match mode {
            FriendTitles::Hidden => Ok(None),
            FriendTitles::Separate => Ok(Some(
                self.catalog
                    .upsert_library(
                        FRIENDS_LIBRARY,
                        LibraryKind::Mixed,
                        &json!({ "friendOnly": true }),
                    )
                    .await
                    .map_err(|e| FriendError::Other(e.to_string()))?,
            )),
            FriendTitles::Mixed => {
                let want = if kind == "movie" {
                    vec!["movies", "mixed"]
                } else {
                    vec!["shows", "anime", "mixed"]
                };
                let id: Option<i64> = sqlx::query_scalar("SELECT id FROM libraries WHERE kind = ANY($1) AND name <> $2 ORDER BY (kind = $3) DESC, id LIMIT 1").bind(&want).bind(FRIENDS_LIBRARY).bind(want[0]).fetch_optional(&self.pool).await?;
                match id {
                    Some(i) => Ok(Some(LibraryId(i))),
                    None => Ok(Some(
                        self.catalog
                            .upsert_library(
                                FRIENDS_LIBRARY,
                                LibraryKind::Mixed,
                                &json!({ "friendOnly": true }),
                            )
                            .await
                            .map_err(|e| FriendError::Other(e.to_string()))?,
                    )),
                }
            }
        }
    }

    async fn import_library(
        &self,
        client: &FriendClient,
        server: &ServerRow,
        source_id: tachyon_catalog::SourceId,
        lib: &LibraryRow,
        opts: &Options,
    ) -> Result<ImportStats, FriendError> {
        let pass_start = Utc::now();
        // Whole-catalog rescans: the first time and then at most every `full_rescan_hours`.
        let full = lib
            .last_full_at
            .is_none_or(|t| pass_start - t >= ChronoDuration::hours(opts.full_rescan_hours as i64));
        let since = if full { None } else { Some(lib.updated_cursor) };
        let friends_lib = self.friends_library(opts.friend_titles, &lib.kind).await?;
        let cx = Ctx {
            f: self,
            server,
            source_id,
            section: &lib.section_key,
            mode: opts.friend_titles,
            friends_lib,
        };
        let mut stats = ImportStats {
            full,
            ..Default::default()
        };
        let mut newest = lib.updated_cursor;
        if lib.kind == "movie" {
            let mut start = 0;
            loop {
                let page = client
                    .page(&lib.section_key, TYPE_MOVIE, start, since)
                    .await?;
                if page.items.is_empty() {
                    break;
                }
                for it in &page.items {
                    newest = newest.max(it.updated_at.unwrap_or(0));
                    stats += cx.movie(it).await?;
                }
                start += page.items.len();
                if start >= page.total {
                    break;
                }
            }
        } else {
            let mut shows: HashMap<String, TitleId> = HashMap::new();
            let mut start = 0;
            loop {
                let page = client
                    .page(&lib.section_key, TYPE_SHOW, start, since)
                    .await?;
                if page.items.is_empty() {
                    break;
                }
                for it in &page.items {
                    newest = newest.max(it.updated_at.unwrap_or(0));
                    if let Some(id) = cx.show(it, &mut stats).await? {
                        shows.insert(it.rating_key.clone(), id);
                    }
                }
                start += page.items.len();
                if start >= page.total {
                    break;
                }
            }
            let mut start = 0;
            loop {
                let page = client
                    .page(&lib.section_key, TYPE_EPISODE, start, since)
                    .await?;
                if page.items.is_empty() {
                    break;
                }
                for it in &page.items {
                    newest = newest.max(it.updated_at.unwrap_or(0));
                    stats += cx.episode(it, &mut shows, client).await?;
                }
                start += page.items.len();
                if start >= page.total {
                    break;
                }
            }
        }
        if full {
            stats.removed = self
                .remove_stale(&server.machine_id, &lib.section_key, pass_start)
                .await?;
        }
        let items: i64 = sqlx::query_scalar("SELECT count(*) FROM plex_remote_items WHERE machine_id = $1 AND section_key = $2 AND file_id > 0").bind(&server.machine_id).bind(&lib.section_key).fetch_one(&self.pool).await?;
        sqlx::query(
            "UPDATE plex_libraries SET items = $3, last_import_at = now(), last_full_at = CASE WHEN $4 THEN now() ELSE last_full_at END, updated_cursor = $5
             WHERE machine_id = $1 AND section_key = $2",
        )
        .bind(&server.machine_id)
        .bind(&lib.section_key)
        .bind(items as i32)
        .bind(full)
        .bind(newest)
        .execute(&self.pool)
        .await?;
        Ok(stats)
    }

    /// After a whole-catalog pass: what the server no longer lists goes away (its file, and the
    /// titles that existed only because of it).
    async fn remove_stale(
        &self,
        machine_id: &str,
        section: &str,
        before: DateTime<Utc>,
    ) -> Result<u64, FriendError> {
        let rows: Vec<(String, i64, i64, bool)> = sqlx::query_as("SELECT rating_key, file_id, title_id, created FROM plex_remote_items WHERE machine_id = $1 AND section_key = $2 AND seen_at < $3").bind(machine_id).bind(section).bind(before).fetch_all(&self.pool).await?;
        let mut n = 0;
        for (rk, file_id, title_id, created) in rows {
            if file_id > 0 {
                let _ = self.catalog.delete_file(FileId(file_id)).await;
                n += 1;
            }
            sqlx::query("DELETE FROM plex_remote_items WHERE machine_id = $1 AND rating_key = $2")
                .bind(machine_id)
                .bind(&rk)
                .execute(&self.pool)
                .await?;
            if created {
                // a title that only this item made, with nothing else to play
                sqlx::query("DELETE FROM titles t WHERE t.id = $1 AND t.kind IN ('movie', 'episode') AND NOT EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id)").bind(title_id).execute(&self.pool).await?;
            }
        }
        // seasons and shows left empty
        for kind in ["season", "show"] {
            sqlx::query("DELETE FROM titles t WHERE t.kind = $1 AND t.metadata->>'friendOnly' = 'true' AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id)").bind(kind).execute(&self.pool).await?;
        }
        Ok(n)
    }
}

impl Ctx<'_> {
    async fn find_title(
        &self,
        kind: &str,
        ids: &ExternalIds,
    ) -> Result<Option<TitleId>, FriendError> {
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM titles WHERE kind = $1 AND (tmdb_id = $2 OR imdb_id = $3 OR ($1 = 'show' AND tvdb_id = $4))
             ORDER BY (tmdb_id = $2) DESC NULLS LAST, id LIMIT 1",
        )
        .bind(kind)
        .bind(ids.tmdb)
        .bind(&ids.imdb)
        .bind(ids.tvdb)
        .fetch_optional(&self.f.pool)
        .await?;
        Ok(id.map(TitleId))
    }

    async fn mapped(&self, rating_key: &str) -> Result<Option<(i64, i64)>, FriendError> {
        Ok(sqlx::query_as("SELECT title_id, file_id FROM plex_remote_items WHERE machine_id = $1 AND rating_key = $2").bind(&self.server.machine_id).bind(rating_key).fetch_optional(&self.f.pool).await?)
    }

    async fn remember(
        &self,
        rating_key: &str,
        title: TitleId,
        file: i64,
        created: bool,
    ) -> Result<(), FriendError> {
        sqlx::query(
            "INSERT INTO plex_remote_items (machine_id, rating_key, section_key, title_id, file_id, created, seen_at) VALUES ($1, $2, $3, $4, $5, $6, now())
             ON CONFLICT (machine_id, rating_key) DO UPDATE SET title_id = EXCLUDED.title_id, file_id = EXCLUDED.file_id, section_key = EXCLUDED.section_key,
                 created = plex_remote_items.created OR EXCLUDED.created, seen_at = now()",
        )
        .bind(&self.server.machine_id)
        .bind(rating_key)
        .bind(self.section)
        .bind(title.0)
        .bind(file)
        .bind(created)
        .execute(&self.f.pool)
        .await?;
        Ok(())
    }

    fn new_title(&self, it: &Item, ids: &ExternalIds, friend_only: bool) -> NewTitle {
        NewTitle {
            name: it.title.clone(),
            year: it.year,
            tmdb_id: ids.tmdb,
            tvdb_id: ids.tvdb,
            imdb_id: ids.imdb.clone(),
            air_date: it.aired(),
            overview: Some(it.summary.clone()).filter(|s| !s.is_empty()),
            metadata: friend_only.then(|| json!({ "friendOnly": true })),
            library_id: self.friends_lib,
            ..Default::default()
        }
    }

    /// Stores the item's file on the friend source, attached to `title`.
    async fn attach_file(&self, it: &Item, title: TitleId) -> Result<Option<FileId>, FriendError> {
        let Some(info) = file_info(it) else {
            return Ok(None);
        };
        let cat = &self.f.catalog;
        let mtime = it.updated_at.and_then(|t| DateTime::from_timestamp(t, 0));
        let file = cat
            .upsert_file(
                self.source_id,
                &info.path,
                info.size,
                None,
                mtime,
                &info.release,
            )
            .await
            .map_err(|e| FriendError::Other(e.to_string()))?;
        let probed: bool =
            sqlx::query_scalar("SELECT probed_at IS NOT NULL FROM files WHERE id = $1")
                .bind(file)
                .fetch_one(&self.f.pool)
                .await?;
        if !probed {
            cat.record_probe(file, info.duration_ms, &info.container, &info.streams)
                .await
                .map_err(|e| FriendError::Other(e.to_string()))?;
        }
        cat.attach_file_to_title(file, title)
            .await
            .map_err(|e| FriendError::Other(e.to_string()))?;
        Ok(Some(file))
    }

    async fn movie(&self, it: &Item) -> Result<ImportStats, FriendError> {
        let mut st = ImportStats {
            items: 1,
            ..Default::default()
        };
        if file_info(it).is_none() {
            st.skipped = 1;
            return Ok(st);
        }
        let ids = it.external_ids();
        let (title, created) = match self.mapped(&it.rating_key).await? {
            Some((t, _)) => (TitleId(t), false),
            None => match self.find_title("movie", &ids).await? {
                Some(t) => {
                    st.attached = 1;
                    (t, false)
                }
                None if self.mode == FriendTitles::Hidden => {
                    st.skipped = 1;
                    return Ok(st);
                }
                None => {
                    st.created = 1;
                    (
                        self.f
                            .catalog
                            .upsert_movie(&self.new_title(it, &ids, true))
                            .await
                            .map_err(|e| FriendError::Other(e.to_string()))?,
                        true,
                    )
                }
            },
        };
        if let Some(file) = self.attach_file(it, title).await? {
            self.remember(&it.rating_key, title, file.0, created)
                .await?;
        }
        Ok(st)
    }

    /// A show of the friend's catalog: matched to yours, or created marked as a friend's.
    async fn show(&self, it: &Item, st: &mut ImportStats) -> Result<Option<TitleId>, FriendError> {
        if let Some((t, _)) = self.mapped(&it.rating_key).await? {
            self.remember(&it.rating_key, TitleId(t), 0, false).await?;
            return Ok(Some(TitleId(t)));
        }
        let ids = it.external_ids();
        let (title, created) = match self.find_title("show", &ids).await? {
            Some(t) => (t, false),
            None if self.mode == FriendTitles::Hidden => return Ok(None),
            None => (
                self.f
                    .catalog
                    .upsert_show(&self.new_title(it, &ids, true))
                    .await
                    .map_err(|e| FriendError::Other(e.to_string()))?,
                true,
            ),
        };
        if created {
            st.created += 1;
        }
        self.remember(&it.rating_key, title, 0, created).await?;
        Ok(Some(title))
    }

    async fn episode(
        &self,
        it: &Item,
        shows: &mut HashMap<String, TitleId>,
        client: &FriendClient,
    ) -> Result<ImportStats, FriendError> {
        let mut st = ImportStats {
            items: 1,
            ..Default::default()
        };
        let (Some(show_rk), Some(season_no), Some(ep_no)) =
            (it.grandparent_rating_key.clone(), it.parent_index, it.index)
        else {
            st.skipped = 1;
            return Ok(st);
        };
        if file_info(it).is_none() {
            st.skipped = 1;
            return Ok(st);
        }
        let show = match shows.get(&show_rk) {
            Some(s) => Some(*s),
            None => match self.mapped(&show_rk).await? {
                Some((t, _)) => Some(TitleId(t)),
                // a show this pass did not list (incremental): ask for it once
                None => match client.item(&show_rk).await {
                    Ok(si) => self.show(&si, &mut st).await?,
                    Err(_) => None,
                },
            },
        };
        let Some(show) = show else {
            st.skipped = 1;
            return Ok(st);
        };
        shows.insert(show_rk, show);
        let show_created: bool = sqlx::query_scalar(
            "SELECT coalesce(metadata->>'friendOnly' = 'true', false) FROM titles WHERE id = $1",
        )
        .bind(show.0)
        .fetch_optional(&self.f.pool)
        .await?
        .unwrap_or(false);
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT e.id FROM titles se JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode' AND e.episode_number = $3
             WHERE se.parent_id = $1 AND se.kind = 'season' AND se.season_number = $2",
        )
        .bind(show.0)
        .bind(season_no)
        .bind(ep_no)
        .fetch_optional(&self.f.pool)
        .await?;
        let cat = &self.f.catalog;
        let (episode, created) = match existing {
            Some(e) => {
                if self.mapped(&it.rating_key).await?.is_none() {
                    st.attached = 1;
                }
                (TitleId(e), false)
            }
            // missing from your show: only a friend-only show, or the mixed setting, gets it added
            None if show_created || self.mode == FriendTitles::Mixed => {
                let season_id: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE parent_id = $1 AND kind = 'season' AND season_number = $2").bind(show.0).bind(season_no).fetch_optional(&self.f.pool).await?;
                let season = match season_id {
                    Some(s) => TitleId(s),
                    None => cat
                        .upsert_season(
                            show,
                            season_no,
                            &NewTitle {
                                metadata: Some(json!({ "friendOnly": true })),
                                ..NewTitle::new("")
                            },
                        )
                        .await
                        .map_err(|e| FriendError::Other(e.to_string()))?,
                };
                let nt = NewTitle {
                    name: it.title.clone(),
                    air_date: it.aired(),
                    year: it.year,
                    overview: Some(it.summary.clone()).filter(|s| !s.is_empty()),
                    metadata: Some(json!({ "friendOnly": true })),
                    ..Default::default()
                };
                st.created = 1;
                (
                    cat.upsert_episode(season, ep_no, &nt)
                        .await
                        .map_err(|e| FriendError::Other(e.to_string()))?,
                    true,
                )
            }
            None => {
                st.skipped = 1;
                return Ok(st);
            }
        };
        if let Some(file) = self.attach_file(it, episode).await? {
            self.remember(&it.rating_key, episode, file.0, created)
                .await?;
        }
        Ok(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tachyon_metadata::plex::parse_page;

    #[test]
    fn an_items_file_comes_from_its_first_part() {
        let body = br#"{"MediaContainer":{"size":1,"Metadata":[{"ratingKey":"7","type":"movie","title":"Heat","year":1995,"duration":10200000,
          "Guid":[{"id":"imdb://tt0113277"},{"id":"tmdb://949"}],
          "Media":[{"container":"mkv","videoCodec":"hevc","audioCodec":"eac3","audioChannels":6,"width":3840,"height":2160,"bitrate":20000,
            "Part":[{"id":99,"key":"/library/parts/99/1700000000/Heat%20(1995).mkv","file":"/data/Heat.mkv","size":5000000000,"container":"mkv","duration":10200000}]}]}]}}"#;
        let item = parse_page(body).unwrap().items.remove(0);
        let ids = item.external_ids();
        assert_eq!(
            (ids.tmdb, ids.imdb.as_deref()),
            (Some(949), Some("tt0113277"))
        );
        let f = file_info(&item).unwrap();
        assert_eq!(f.path, "99/1700000000/Heat (1995).mkv");
        assert_eq!(
            (f.size, f.duration_ms, f.container.as_str()),
            (5_000_000_000, 10_200_000, "mkv")
        );
        assert_eq!(f.release["resolution"], 2160);
        assert_eq!(f.release["video_codec"], "H265");
        assert_eq!(f.streams.len(), 2);
        assert_eq!(f.streams[0].bitrate, Some(20_000_000));
        assert_eq!(f.streams[1].channels, Some(6));
    }

    #[test]
    fn an_item_without_a_part_has_no_file() {
        let body =
            br#"{"MediaContainer":{"Metadata":[{"ratingKey":"8","type":"movie","title":"X"}]}}"#;
        assert!(file_info(&parse_page(body).unwrap().items[0]).is_none());
    }
}
