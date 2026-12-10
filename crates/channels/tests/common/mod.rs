#![allow(dead_code)]
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;

static N: AtomicU32 = AtomicU32::new(0);

pub struct Db {
    pub pool: PgPool,
    admin: PgPool,
    name: String,
    source: i64,
}

impl Db {
    pub async fn new() -> Option<Db> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .ok()?;
        let name = format!(
            "tachyon_ch_{}_{}",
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
        tachyon_catalog::Catalog::from_pool(pool.clone())
            .migrate()
            .await
            .unwrap();
        let source: i64 = sqlx::query_scalar(
            "INSERT INTO sources (name, kind) VALUES ('test', 'local') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        Some(Db {
            pool,
            admin,
            name,
            source,
        })
    }

    pub async fn finish(self) {
        self.pool.close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    /// A show with `eps` episodes of `minutes` each, all with an available file. Returns the show id and episode ids.
    pub async fn show(
        &self,
        name: &str,
        genres: &[&str],
        rating: &str,
        eps: i32,
        minutes: i64,
    ) -> (i64, Vec<i64>) {
        let meta =
            json!({ "genres": genres, "contentRating": rating, "plexKey": format!("pk-{name}") });
        let show: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, metadata) VALUES ('show', $1, $1, $2) RETURNING id").bind(name).bind(&meta).fetch_one(&self.pool).await.unwrap();
        let season: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, season_number) VALUES ('season', $1, 'Season 1', 'Season 1', 1) RETURNING id").bind(show).fetch_one(&self.pool).await.unwrap();
        let mut ids = vec![];
        for e in 1..=eps {
            let id: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, episode_number, season_number, metadata) VALUES ('episode', $1, $2, $2, $3, 1, $4) RETURNING id")
                .bind(season)
                .bind(format!("Ep {e}"))
                .bind(e)
                .bind(json!({ "plexKey": format!("pk-{name}-{e}") }))
                .fetch_one(&self.pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO files (source_id, title_id, path, size, duration_ms) VALUES ($1, $2, $3, 1, $4)").bind(self.source).bind(id).bind(format!("/{name}/{e}.mkv")).bind(minutes * 60_000).execute(&self.pool).await.unwrap();
            ids.push(id);
        }
        (show, ids)
    }

    pub async fn movie(&self, name: &str, genres: &[&str], rating: &str, minutes: i64) -> i64 {
        let id: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, year, metadata) VALUES ('movie', $1, $1, 2001, $2) RETURNING id").bind(name).bind(json!({ "genres": genres, "contentRating": rating })).fetch_one(&self.pool).await.unwrap();
        sqlx::query("INSERT INTO files (source_id, title_id, path, size, duration_ms) VALUES ($1, $2, $3, 1, $4)").bind(self.source).bind(id).bind(format!("/m/{name}.mkv")).bind(minutes * 60_000).execute(&self.pool).await.unwrap();
        id
    }
}
