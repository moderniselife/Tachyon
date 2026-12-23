//! Covers for courses: the picture in a course's folder (`cover.jpg`, or the only image there)
//! becomes the course's poster. Courses without one get the poster the generated-posters task
//! makes from the first lesson's video, as any show without art does.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;
use tachyon_source::Source;

/// Pictures bigger than this are not read.
const MAX_BYTES: i64 = 8 << 20;

pub fn spawn(catalog: Catalog, sources: HashMap<String, Arc<Source>>, art: ArtStore) {
    tokio::spawn(async move {
        // let the server settle after a start
        tokio::time::sleep(Duration::from_secs(90)).await;
        loop {
            match pass(&catalog, &sources, &art).await {
                Ok(n) if n > 0 => tracing::info!(covers = n, "course covers set"),
                Ok(_) => {}
                Err(e) => tracing::warn!("course covers: {e}"),
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

/// Sets the poster of every course whose folder picture is new. Each picture is tried once.
async fn pass(
    catalog: &Catalog,
    sources: &HashMap<String, Arc<Source>>,
    art: &ArtStore,
) -> anyhow::Result<usize> {
    let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT ci.title_id, s.name, ci.detected->>'cover', coalesce(f.size, 0)
         FROM course_info ci
         JOIN titles t ON t.id = ci.title_id
         JOIN sources s ON s.id = ci.source_id
         LEFT JOIN files f ON f.source_id = ci.source_id AND f.path = ci.detected->>'cover'
         WHERE ci.detected->>'cover' IS NOT NULL
           AND ci.detected->>'cover' IS DISTINCT FROM ci.detected->>'coverTried'
           AND (coalesce(t.metadata->>'poster', '') = '' OR t.metadata->>'posterGenerated' = 'true')
         LIMIT 50",
    )
    .fetch_all(catalog.pool())
    .await?;
    let mut set = 0;
    for (title, source, path, size) in rows {
        let done = async {
            let src = sources.get(&source)?;
            if size > MAX_BYTES {
                return None;
            }
            let len = if size > 0 { size as usize } else { 1 << 20 };
            let bytes = src.read(&path, 0, len).await.ok()?;
            let key = art.put(&bytes).await.ok()?;
            Some(key)
        }
        .await;
        if let Some(key) = &done {
            sqlx::query(
                "UPDATE titles SET metadata = metadata || jsonb_build_object('poster', $2::text, 'posterGenerated', false), updated_at = now()
                 WHERE id = $1",
            )
            .bind(title)
            .bind(tachyon_metadata::art::url_for(key))
            .execute(catalog.pool())
            .await?;
            set += 1;
        }
        // tried, whatever came of it: a broken picture is not read again until the folder's changes
        sqlx::query(
            "UPDATE course_info SET detected = detected || jsonb_build_object('coverTried', detected->>'cover') WHERE title_id = $1",
        )
        .bind(title)
        .execute(catalog.pool())
        .await?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;
    use tachyon_catalog::{LibraryKind, SourceKind};
    use tachyon_ingest::{FileEvent, Ingester};
    use tachyon_source::{SourceConfig, SourceKind as CfgKind};

    /// A course folder with a picture becomes a course with that picture as its poster; asking
    /// again does nothing. Needs `TACHYON_TEST_DATABASE_URL` (skipped with a note otherwise).
    #[tokio::test]
    async fn the_picture_in_the_folder_becomes_the_poster() {
        let Ok(url) = std::env::var("TACHYON_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .unwrap();
        let name = format!("tachyon_covers_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();

        let dir = std::env::temp_dir().join(format!("tachyon-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("edu/Rust Course")).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.join("edu/Rust Course/cover.png"), png.get_ref()).unwrap();
        let src = Source::new(SourceConfig {
            name: "disk".into(),
            kind: CfgKind::Local,
            base_url: String::new(),
            root: Some(dir.clone()),
            user: None,
            password: None,
            max_connections: 2,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        })
        .unwrap();
        cat.upsert_source("disk", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        cat.upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
        let ingest = Ingester::new(cat.clone());
        ingest.refresh_libraries().await.unwrap();
        let size = png.get_ref().len() as u64;
        ingest
            .ingest_events(vec![
                FileEvent::added("disk", "edu/Rust Course/01 Intro.mp4", Some(10)),
                FileEvent::added("disk", "edu/Rust Course/cover.png", Some(size)),
            ])
            .await
            .unwrap();
        let art_dir = dir.join("art");
        let art = ArtStore::new(&art_dir).unwrap();
        let sources = HashMap::from([("disk".to_string(), Arc::new(src))]);

        assert_eq!(pass(&cat, &sources, &art).await.unwrap(), 1);
        let poster: String =
            sqlx::query_scalar("SELECT metadata->>'poster' FROM titles WHERE kind = 'show'")
                .fetch_one(cat.pool())
                .await
                .unwrap();
        let key = tachyon_metadata::art::key_from_url(&poster)
            .expect("an art url")
            .to_owned();
        assert!(
            art.variant(&key, None).await.is_ok(),
            "the picture is in the art store"
        );
        // tried once
        assert_eq!(pass(&cat, &sources, &art).await.unwrap(), 0);

        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
