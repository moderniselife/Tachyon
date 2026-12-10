//! The friend-servers service: account link, the servers shared with it, connections, health,
//! and the live `Source`s that read their files.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::Serialize;
use sqlx::types::Json;
use sqlx::PgPool;
use tachyon_catalog::{Catalog, SourceKind};
use tachyon_source::{Source, SourceConfig};

use crate::account::{self, order_connections, Connection, Pin, PlexTv};
use crate::client::FriendClient;
use crate::identity::Identity;
use crate::limit::{Busy, Lease, Streams};
use crate::settings::{self, Options};

#[derive(Debug, thiserror::Error)]
pub enum FriendError {
    #[error("no Plex account is linked")]
    NotLinked,
    #[error("no such friend server")]
    UnknownServer,
    #[error("{0} is not enabled for streaming")]
    NotEnabled(String),
    #[error("{0} is not answering right now: {1}")]
    Offline(String, String),
    #[error(transparent)]
    Busy(#[from] Busy),
    #[error("{0}")]
    Plex(String),
    #[error("{0}")]
    Other(String),
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
}

impl From<account::AccountError> for FriendError {
    fn from(e: account::AccountError) -> Self {
        FriendError::Plex(e.to_string())
    }
}

impl From<tachyon_metadata::plex::PlexError> for FriendError {
    fn from(e: tachyon_metadata::plex::PlexError) -> Self {
        FriendError::Plex(e.to_string())
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ServerRow {
    pub machine_id: String,
    pub name: String,
    pub owner_name: Option<String>,
    pub owned: bool,
    pub enabled: bool,
    pub access_token: String,
    pub connections: Json<Vec<Connection>>,
    pub base_url: Option<String>,
    pub source_name: Option<String>,
    pub online: Option<bool>,
    pub latency_ms: Option<i32>,
    pub checked_at: Option<chrono::DateTime<chrono::Utc>>,
    pub error: Option<String>,
    pub items_imported: i32,
    pub last_import_at: Option<chrono::DateTime<chrono::Utc>>,
    pub import_error: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRow {
    pub machine_id: String,
    pub section_key: String,
    pub title: String,
    pub kind: String,
    pub enabled: bool,
    pub items: i32,
    pub last_import_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_full_at: Option<chrono::DateTime<chrono::Utc>>,
    pub updated_cursor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinState {
    Pending,
    Linked(String),
    Expired,
}

/// The source name for a server's files: `plex-` and the start of its machine identifier.
pub fn source_name(machine_id: &str) -> String {
    let short: String = machine_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    format!("plex-{}", short.to_ascii_lowercase())
}

pub struct PlexFriends {
    pub(crate) pool: PgPool,
    pub(crate) catalog: Catalog,
    tv_bases: Option<(String, String)>,
    identity: Identity,
    pub streams: Streams,
    sources: RwLock<HashMap<String, Arc<Source>>>,
    pins: Mutex<HashMap<i64, (Pin, std::time::Instant)>>,
    pub(crate) hls: Mutex<HashMap<String, crate::proxy::HlsSession>>,
    importing: Mutex<std::collections::HashSet<String>>,
}

impl PlexFriends {
    /// Loads (or creates) Tachyon's client identifier. `tv_bases` points plex.tv at a mock in tests.
    pub async fn new(
        pool: PgPool,
        tv_bases: Option<(String, String)>,
    ) -> Result<Arc<Self>, FriendError> {
        let mut opts = settings::options(&pool).await?;
        if opts.client_id.is_empty() {
            opts.client_id = Identity::generate_client_id();
            settings::save_options(&pool, &opts).await?;
        }
        let me = Arc::new(Self {
            catalog: Catalog::from_pool(pool.clone()),
            pool,
            tv_bases,
            identity: Identity::new(opts.client_id),
            streams: Streams::default(),
            sources: Default::default(),
            pins: Default::default(),
            hls: Default::default(),
            importing: Default::default(),
        });
        // sources of servers that were enabled before the restart
        for s in me
            .servers()
            .await?
            .into_iter()
            .filter(|s| s.enabled && s.base_url.is_some())
        {
            me.rebuild_source(&s).await;
        }
        Ok(me)
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn tv(&self) -> PlexTv {
        match &self.tv_bases {
            Some((a, b)) => PlexTv::with_bases(self.identity.clone(), a, b),
            None => PlexTv::new(self.identity.clone()),
        }
    }

    pub async fn options(&self) -> Result<Options, FriendError> {
        let mut o = settings::options(&self.pool).await?;
        o.client_id = self.identity.client_id.clone();
        Ok(o)
    }

    // ---- account ----------------------------------------------------------------------------

    pub async fn account(&self) -> Result<Option<settings::Account>, FriendError> {
        Ok(settings::account(&self.pool).await?)
    }

    /// Links an existing account token (pasted, or from the PIN flow): checks it with plex.tv, keeps
    /// it, and lists the servers shared with the account.
    pub async fn link_token(&self, token: &str) -> Result<String, FriendError> {
        let token = token.trim();
        if token.is_empty() {
            return Err(FriendError::Other("the token is empty".into()));
        }
        let username = self.tv().username(token).await?;
        let acct = settings::Account {
            token: token.to_owned(),
            username: username.clone(),
            linked_at: Some(chrono::Utc::now()),
        };
        settings::set_value(
            &self.pool,
            settings::ACCOUNT_KEY,
            &serde_json::to_value(&acct).expect("account serialize"),
        )
        .await?;
        if let Err(e) = self.refresh_servers().await {
            tracing::warn!("listing the Plex account's servers: {e}");
        }
        Ok(username)
    }

    /// Forgets the token and every server token; imported titles stay but their friend copies are unreachable.
    pub async fn unlink(&self) -> Result<(), FriendError> {
        sqlx::query("DELETE FROM settings WHERE key = $1")
            .bind(settings::ACCOUNT_KEY)
            .execute(&self.pool)
            .await?;
        sqlx::query("UPDATE plex_servers SET access_token = '', enabled = false, online = false, error = 'the Plex account was unlinked'").execute(&self.pool).await?;
        sqlx::query("UPDATE sources SET health = 'down' WHERE kind = 'plex_remote'")
            .execute(&self.pool)
            .await?;
        self.sources.write().unwrap().clear();
        Ok(())
    }

    pub async fn start_pin(&self) -> Result<(Pin, String), FriendError> {
        let pin = self.tv().create_pin().await?;
        let url = account::auth_url(&self.identity.client_id, &pin.code);
        let mut pins = self.pins.lock().unwrap();
        pins.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(1800));
        pins.insert(pin.id, (pin.clone(), std::time::Instant::now()));
        Ok((pin, url))
    }

    /// Asks plex.tv whether the PIN was approved; when it was, links the account.
    pub async fn poll_pin(&self, id: i64) -> Result<PinState, FriendError> {
        let pin = match self.pins.lock().unwrap().get(&id) {
            Some((p, at)) if at.elapsed() < Duration::from_secs(1800) => p.clone(),
            _ => return Ok(PinState::Expired),
        };
        match self.tv().poll_pin(&pin).await? {
            None => Ok(PinState::Pending),
            Some(token) => {
                let name = self.link_token(&token).await?;
                self.pins.lock().unwrap().remove(&id);
                Ok(PinState::Linked(name))
            }
        }
    }

    // ---- servers ----------------------------------------------------------------------------

    pub async fn servers(&self) -> Result<Vec<ServerRow>, FriendError> {
        Ok(sqlx::query_as("SELECT machine_id, name, owner_name, owned, enabled, access_token, connections, base_url, source_name, online, latency_ms, checked_at, error, items_imported, last_import_at, import_error FROM plex_servers ORDER BY owned, lower(name)")
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn server(&self, machine_id: &str) -> Result<ServerRow, FriendError> {
        sqlx::query_as("SELECT machine_id, name, owner_name, owned, enabled, access_token, connections, base_url, source_name, online, latency_ms, checked_at, error, items_imported, last_import_at, import_error FROM plex_servers WHERE machine_id = $1")
            .bind(machine_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(FriendError::UnknownServer)
    }

    pub async fn libraries(
        &self,
        machine_id: Option<&str>,
    ) -> Result<Vec<LibraryRow>, FriendError> {
        Ok(sqlx::query_as("SELECT machine_id, section_key, title, kind, enabled, items, last_import_at, last_full_at, updated_cursor FROM plex_libraries WHERE ($1::text IS NULL OR machine_id = $1) ORDER BY machine_id, lower(title)")
            .bind(machine_id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Lists the account's servers from plex.tv into `plex_servers`, keeping the admin's choices.
    pub async fn refresh_servers(&self) -> Result<usize, FriendError> {
        let acct = self.account().await?.ok_or(FriendError::NotLinked)?;
        let resources = self.tv().resources(&acct.token).await?;
        let mut seen = Vec::new();
        for r in &resources {
            let conns = order_connections(&r.connections);
            sqlx::query(
                "INSERT INTO plex_servers (machine_id, name, owner_name, owned, access_token, connections, seen_at)
                 VALUES ($1, $2, $3, $4, $5, $6, now())
                 ON CONFLICT (machine_id) DO UPDATE SET name = EXCLUDED.name, owner_name = EXCLUDED.owner_name, owned = EXCLUDED.owned,
                     access_token = EXCLUDED.access_token, connections = EXCLUDED.connections, seen_at = now(),
                     -- a moved server must be found again
                     base_url = CASE WHEN plex_servers.connections = EXCLUDED.connections THEN plex_servers.base_url END",
            )
            .bind(&r.client_identifier)
            .bind(&r.name)
            .bind(&r.source_title)
            .bind(r.owned)
            .bind(r.access_token.as_deref().unwrap_or(&acct.token))
            .bind(Json(&conns))
            .execute(&self.pool)
            .await?;
            seen.push(r.client_identifier.clone());
        }
        // shared servers that are gone and were never chosen are forgotten; chosen ones say so
        sqlx::query("DELETE FROM plex_servers WHERE NOT (machine_id = ANY($1)) AND NOT enabled AND items_imported = 0").bind(&seen).execute(&self.pool).await?;
        sqlx::query("UPDATE plex_servers SET online = false, error = 'no longer shared with this account' WHERE NOT (machine_id = ANY($1))").bind(&seen).execute(&self.pool).await?;
        // a renamed server renames its source's label
        sqlx::query("UPDATE sources s SET config = jsonb_set(s.config, '{label}', to_jsonb(p.name)) FROM plex_servers p WHERE s.name = p.source_name AND s.config->>'label' IS DISTINCT FROM p.name").execute(&self.pool).await?;
        Ok(resources.len())
    }

    /// Enables or disables a friend server for streaming. Your own server is not a friend's.
    pub async fn set_enabled(
        &self,
        machine_id: &str,
        enabled: bool,
    ) -> Result<ServerRow, FriendError> {
        let s = self.server(machine_id).await?;
        if s.owned {
            return Err(FriendError::Other(
                "that is your own Plex server: use the Plex import for it".into(),
            ));
        }
        sqlx::query("UPDATE plex_servers SET enabled = $2 WHERE machine_id = $1")
            .bind(machine_id)
            .bind(enabled)
            .execute(&self.pool)
            .await?;
        if enabled {
            // find a working connection and the libraries now, so the admin can pick
            let me = self.server(machine_id).await?;
            if let Err(e) = self.connect(&me).await {
                tracing::info!(server = %me.name, "friend server not reachable yet: {e}");
            } else if let Err(e) = self.sync_libraries(machine_id).await {
                tracing::info!(server = %me.name, "listing the friend's libraries: {e}");
            }
        } else {
            self.sources
                .write()
                .unwrap()
                .remove(&source_name(machine_id));
            sqlx::query("UPDATE plex_libraries SET enabled = false WHERE machine_id = $1")
                .bind(machine_id)
                .execute(&self.pool)
                .await?;
        }
        self.server(machine_id).await
    }

    pub async fn set_library_enabled(
        &self,
        machine_id: &str,
        section_key: &str,
        enabled: bool,
    ) -> Result<(), FriendError> {
        let s = self.server(machine_id).await?;
        if enabled && !s.enabled {
            return Err(FriendError::NotEnabled(s.name));
        }
        let r = sqlx::query(
            "UPDATE plex_libraries SET enabled = $3 WHERE machine_id = $1 AND section_key = $2",
        )
        .bind(machine_id)
        .bind(section_key)
        .bind(enabled)
        .execute(&self.pool)
        .await?;
        if r.rows_affected() == 0 {
            return Err(FriendError::UnknownServer);
        }
        Ok(())
    }

    /// Reads the server's sections into `plex_libraries` (movie and show sections only).
    pub async fn sync_libraries(&self, machine_id: &str) -> Result<usize, FriendError> {
        let client = self.client(machine_id).await?;
        let sections = client.sections().await?;
        let mut n = 0;
        for s in sections
            .iter()
            .filter(|s| s.kind == "movie" || s.kind == "show")
        {
            sqlx::query(
                "INSERT INTO plex_libraries (machine_id, section_key, title, kind) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (machine_id, section_key) DO UPDATE SET title = EXCLUDED.title, kind = EXCLUDED.kind",
            )
            .bind(machine_id)
            .bind(&s.key)
            .bind(&s.title)
            .bind(&s.kind)
            .execute(&self.pool)
            .await?;
            n += 1;
        }
        Ok(n)
    }

    // ---- connections and sources ---------------------------------------------------------------

    fn make_client(&self, s: &ServerRow, base: &str) -> Result<FriendClient, FriendError> {
        Ok(FriendClient::new(
            base,
            &s.access_token,
            &s.name,
            self.identity.clone(),
        )?)
    }

    /// Tries the server's connections in order (direct HTTPS first) and keeps the first that answers.
    pub async fn connect(&self, s: &ServerRow) -> Result<FriendClient, FriendError> {
        if s.access_token.is_empty() {
            return Err(FriendError::NotLinked);
        }
        let mut last = "it has no known address".to_owned();
        for c in order_connections(&s.connections.0) {
            let client = self.make_client(s, &c.uri)?;
            match client.ping(Duration::from_secs(5)).await {
                Ok(d) => {
                    self.mark_up(s, &c.uri, d).await?;
                    return Ok(client);
                }
                Err(e) => {
                    last = format!(
                        "{}: {e}",
                        c.uri
                            .split("://")
                            .nth(1)
                            .unwrap_or(&c.uri)
                            .split('.')
                            .next_back()
                            .unwrap_or("")
                    )
                }
            }
        }
        self.mark_down(s, &last).await?;
        Err(FriendError::Offline(s.name.clone(), last))
    }

    async fn mark_up(
        &self,
        s: &ServerRow,
        base: &str,
        latency: Duration,
    ) -> Result<(), FriendError> {
        let name = source_name(&s.machine_id);
        sqlx::query("UPDATE plex_servers SET base_url = $2, online = true, latency_ms = $3, checked_at = now(), error = NULL, source_name = $4 WHERE machine_id = $1")
            .bind(&s.machine_id)
            .bind(base)
            .bind(latency.as_millis() as i32)
            .bind(&name)
            .execute(&self.pool)
            .await?;
        let health = if latency > Duration::from_secs(2) {
            "degraded"
        } else {
            "healthy"
        };
        sqlx::query("UPDATE sources SET health = $2, latency_p50_ms = $3, updated_at = now() WHERE name = $1").bind(&name).bind(health).bind(latency.as_millis() as i32).execute(&self.pool).await?;
        if s.enabled {
            let mut fresh = s.clone();
            fresh.base_url = Some(base.to_owned());
            self.rebuild_source(&fresh).await;
        }
        Ok(())
    }

    async fn mark_down(&self, s: &ServerRow, why: &str) -> Result<(), FriendError> {
        sqlx::query("UPDATE plex_servers SET online = false, checked_at = now(), error = $2 WHERE machine_id = $1").bind(&s.machine_id).bind(why).execute(&self.pool).await?;
        sqlx::query("UPDATE sources SET health = 'down', updated_at = now() WHERE name = $1")
            .bind(source_name(&s.machine_id))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A client for a server we are not sure is reachable: the stored address if it still answers,
    /// else another connection. Does not require the server to be enabled (the admin lists libraries first).
    pub async fn client(&self, machine_id: &str) -> Result<FriendClient, FriendError> {
        let s = self.server(machine_id).await?;
        if let Some(b) = &s.base_url {
            let c = self.make_client(&s, b)?;
            if s.online == Some(true)
                && s.checked_at
                    .is_some_and(|t| (chrono::Utc::now() - t).num_seconds() < 120)
            {
                return Ok(c);
            }
            if let Ok(d) = c.ping(Duration::from_secs(5)).await {
                self.mark_up(&s, b, d).await?;
                return Ok(c);
            }
        }
        self.connect(&s).await
    }

    /// A client for a server that has just been checked (one small request), for starting a play:
    /// the cached "online" of [`PlexFriends::client`] may be two minutes old.
    pub async fn reachable(&self, machine_id: &str) -> Result<FriendClient, FriendError> {
        let s = self.server(machine_id).await?;
        if !s.enabled {
            return Err(FriendError::NotEnabled(s.name));
        }
        if let Some(b) = &s.base_url {
            let c = self.make_client(&s, b)?;
            if let Ok(d) = c.ping(Duration::from_secs(4)).await {
                self.mark_up(&s, b, d).await?;
                return Ok(c);
            }
        }
        self.connect(&s).await
    }

    /// Like [`PlexFriends::client`] but the server must be enabled for streaming.
    pub async fn playable_client(&self, machine_id: &str) -> Result<FriendClient, FriendError> {
        let s = self.server(machine_id).await?;
        if !s.enabled {
            return Err(FriendError::NotEnabled(s.name));
        }
        self.client(machine_id).await
    }

    /// Registers the server's `plex_remote` source in the catalog; its id.
    pub async fn ensure_source(
        &self,
        s: &ServerRow,
    ) -> Result<(tachyon_catalog::SourceId, String), FriendError> {
        let name = source_name(&s.machine_id);
        let id = self
            .catalog
            .upsert_source(
                &name,
                SourceKind::PlexRemote,
                &serde_json::json!({ "label": s.name, "machineId": s.machine_id }),
            )
            .await
            .map_err(|e| FriendError::Other(e.to_string()))?;
        sqlx::query("UPDATE plex_servers SET source_name = $2 WHERE machine_id = $1")
            .bind(&s.machine_id)
            .bind(&name)
            .execute(&self.pool)
            .await?;
        Ok((id, name))
    }

    /// (Re)builds the live source that reads a server's files (range reads of `/library/parts/...`).
    pub async fn rebuild_source(&self, s: &ServerRow) {
        let Some(base) = &s.base_url else { return };
        let name = source_name(&s.machine_id);
        let max = self.options().await.map(|o| o.max_streams).unwrap_or(2);
        let cfg = SourceConfig {
            name: name.clone(),
            kind: tachyon_source::SourceKind::Http,
            base_url: format!("{}/library/parts", base.trim_end_matches('/')),
            root: None,
            user: None,
            password: None,
            // a few ranges at a time per stream, never more than the stream limit's worth
            max_connections: (max * 2).clamp(2, 8),
            start_chunk_seconds: None,
            slow_ms: Some(8000),
            link_cache_secs: Some(0),
            requests_per_minute: Some(600),
        };
        let headers = match FriendClient::new(base, &s.access_token, &s.name, self.identity.clone())
        {
            Ok(c) => c.headers(),
            Err(_) => return,
        };
        match Source::new(cfg) {
            Ok(src) => {
                self.sources
                    .write()
                    .unwrap()
                    .insert(name, Arc::new(src.with_headers(headers)));
            }
            Err(e) => tracing::warn!(server = %s.name, "friend source: {e}"),
        }
    }

    /// The live source of a friend server, by source name (`plex-...`).
    pub fn source(&self, name: &str) -> Option<Arc<Source>> {
        self.sources.read().unwrap().get(name).cloned()
    }

    pub fn is_friend_source(&self, name: &str) -> bool {
        name.starts_with("plex-") && self.sources.read().unwrap().contains_key(name)
    }

    pub fn source_down(&self, name: &str) -> bool {
        self.source(name).is_none_or(|s| {
            let h = s.health();
            h.state == tachyon_source::health::State::Down || h.circuit_open
        })
    }

    /// The friend's item a catalog file was imported from: (machine id, rating key).
    pub async fn item_of_file(
        &self,
        file_id: i64,
    ) -> Result<Option<(String, String)>, FriendError> {
        Ok(sqlx::query_as(
            "SELECT machine_id, rating_key FROM plex_remote_items WHERE file_id = $1 LIMIT 1",
        )
        .bind(file_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Server of a source name.
    pub async fn server_of_source(&self, source: &str) -> Result<Option<ServerRow>, FriendError> {
        Ok(sqlx::query_as("SELECT machine_id, name, owner_name, owned, enabled, access_token, connections, base_url, source_name, online, latency_ms, checked_at, error, items_imported, last_import_at, import_error FROM plex_servers WHERE source_name = $1")
            .bind(source)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Health check of every enabled server (one tiny request each).
    pub async fn check_all(&self) {
        let Ok(servers) = self.servers().await else {
            return;
        };
        for s in servers.into_iter().filter(|s| s.enabled) {
            if let Err(e) = self.connect_keep(&s).await {
                tracing::debug!(server = %s.name, "health check: {e}");
            }
        }
    }

    async fn connect_keep(&self, s: &ServerRow) -> Result<(), FriendError> {
        if let Some(b) = &s.base_url {
            let c = self.make_client(s, b)?;
            if let Ok(d) = c.ping(Duration::from_secs(6)).await {
                return self.mark_up(s, b, d).await;
            }
        }
        self.connect(s).await.map(|_| ())
    }

    // ---- stream slots ---------------------------------------------------------------------------

    /// Takes one of a friend server's stream slots for a player session.
    pub async fn reserve(&self, machine_id: &str, session: &str) -> Result<(), FriendError> {
        let s = self.server(machine_id).await?;
        let max = self.options().await?.max_streams;
        self.streams.reserve(machine_id, &s.name, session, max)?;
        Ok(())
    }

    /// A slot that is given back when dropped (a channel's airing).
    pub async fn lease(&self, machine_id: &str, session: &str) -> Result<Lease, FriendError> {
        let s = self.server(machine_id).await?;
        let max = self.options().await?.max_streams;
        Ok(self.streams.lease(machine_id, &s.name, session, max)?)
    }

    pub fn touch(&self, session: &str) {
        self.streams.touch(session);
    }

    /// Whether `session` is a stream from a friend's server, and its server's name.
    pub async fn playing_from(&self, session: &str) -> Option<String> {
        let machine = self.streams.holds(session)?;
        self.server(&machine).await.ok().map(|s| s.name)
    }

    /// Gives the session's slot back and stops its transcode on the friend's server.
    pub async fn release(&self, session: &str) {
        self.streams.release(session);
        let h = self.hls.lock().unwrap().remove(session);
        if let Some(h) = h {
            if let Ok(c) = self.client(&h.machine_id).await {
                c.stop_transcode(&h.plex_session).await;
            }
        }
    }

    pub(crate) fn begin_import(&self, machine_id: &str) -> bool {
        self.importing.lock().unwrap().insert(machine_id.to_owned())
    }

    pub(crate) fn end_import(&self, machine_id: &str) {
        self.importing.lock().unwrap().remove(machine_id);
    }

    pub fn importing(&self, machine_id: &str) -> bool {
        self.importing.lock().unwrap().contains(machine_id)
    }

    /// The background loop: health every five minutes, the account's servers hourly, idle stream
    /// slots swept, catalog imports when due (incremental every six hours, a full rescan at most daily).
    pub async fn run(self: Arc<Self>) {
        let mut tick = 0u64;
        loop {
            tokio::time::sleep(Duration::from_secs(300)).await;
            tick += 1;
            if tick.is_multiple_of(12) {
                if let Err(e) = self.refresh_servers().await {
                    tracing::debug!("refreshing friend servers: {e}");
                }
            }
            self.check_all().await;
            for session in self.streams.sweep(Duration::from_secs(900)) {
                self.release(&session).await;
            }
            if tick % 72 == 1 {
                self.import_due().await;
            }
        }
    }
}
