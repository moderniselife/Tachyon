//! Backdrop focus points: for every title's backdrop, where to keep in view when an app crops
//! the wide picture to a tall screen (faces first, else the busiest part; see
//! `tachyon_poster::focus`). Worked out once, in the background, and stored with the title as
//! `metadata.backdropFocus = {for, x, y, method}`, where `for` is the backdrop address it was
//! made for: a title whose backdrop changes (or has none looked at yet) is simply a candidate
//! again, so new artwork and everything already in the library are handled by the same loop.
//! A backdrop that can't be read is recorded with no point (`{for}`) and left alone until it
//! changes. Cheap (a decode and a small face search), so no budget, but only while nobody is
//! watching. What the apps have shown most recently (the billboard, the rows people scroll) goes
//! first, so the pictures people actually see are framed within minutes rather than after the
//! whole library.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;

use crate::admin_hooks::Tasks;
use crate::App;

/// Titles looked at in one go.
const BATCH: i64 = 25;

pub fn spawn(app: Arc<App>, catalog: Catalog, art: ArtStore, tasks: Arc<Tasks>) {
    tasks.register(
        "backdrop-focus",
        "Backdrop focus points",
        "Finds the face (or the busiest part) of each backdrop so the apps keep it in view when they crop the picture to a tall screen.",
        "continuous",
        None,
        false,
    );
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            while crate::posters::busy(&app) {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            tasks.start("backdrop-focus");
            match pass(&catalog, &art, BATCH).await {
                Ok(0) => {
                    tasks.finish(
                        "backdrop-focus",
                        "every backdrop has its focus point".into(),
                    );
                    tokio::time::sleep(Duration::from_secs(900)).await;
                }
                Ok(n) => {
                    tasks.finish("backdrop-focus", format!("{n} backdrops looked at"));
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(e) => {
                    tracing::warn!("backdrop focus: {e}");
                    tasks.finish("backdrop-focus", format!("failed: {e}"));
                    tokio::time::sleep(Duration::from_secs(300)).await;
                }
            }
        }
    });
}

/// Looks at up to `limit` backdrops that have no focus point for their current address, and
/// stores what it finds. Returns how many it handled.
pub(crate) async fn pass(catalog: &Catalog, art: &ArtStore, limit: i64) -> anyhow::Result<usize> {
    let wanted: Vec<(i64, String)> = sqlx::query_as(
        "SELECT t.id, t.metadata->>'backdrop' FROM titles t
         LEFT JOIN (SELECT title_id, max(last_shown) AS shown FROM title_impressions
                    GROUP BY title_id) i ON i.title_id = t.id
         WHERE coalesce(t.metadata->>'backdrop', '') <> ''
           AND t.metadata->'backdropFocus'->>'for' IS DISTINCT FROM t.metadata->>'backdrop'
         ORDER BY i.shown DESC NULLS LAST, t.id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(catalog.pool())
    .await?;
    for (id, url) in &wanted {
        let found = focus_of_art(art, url).await;
        let set = match &found {
            Some(f) => json!({
                "for": url,
                "x": (f.x * 1000.0).round() / 1000.0,
                "y": (f.y * 1000.0).round() / 1000.0,
                "method": f.method.name(),
            }),
            None => json!({ "for": url }),
        };
        // Only if the backdrop is still the one that was looked at.
        sqlx::query(
            "UPDATE titles SET metadata = metadata || jsonb_build_object('backdropFocus', $2::jsonb)
             WHERE id = $1 AND metadata->>'backdrop' = $3",
        )
        .bind(id)
        .bind(set)
        .bind(url)
        .execute(catalog.pool())
        .await?;
    }
    Ok(wanted.len())
}

/// The focus point of a stored backdrop (`/api/v1/art/<key>`); None for one that isn't stored
/// here or isn't a readable picture.
async fn focus_of_art(art: &ArtStore, url: &str) -> Option<tachyon_poster::focus::Focus> {
    let key = tachyon_metadata::art::key_from_url(url)?;
    let original = art.original(key).await.ok()?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&original.bytes).ok()?.to_rgb8();
        Some(tachyon_poster::focus::focus_of(&img))
    })
    .await
    .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;
    use tachyon_catalog::{LibraryKind, NewTitle};

    /// A dark picture with a chequered patch at x 480..560 of 640, y 100..180 of 360.
    fn picture() -> Vec<u8> {
        let img = image::RgbImage::from_fn(640, 360, |x, y| {
            if (480..560).contains(&x) && (100..180).contains(&y) {
                if ((x / 8) + (y / 8)) % 2 == 0 {
                    image::Rgb([240, 240, 240])
                } else {
                    image::Rgb([10, 10, 10])
                }
            } else {
                image::Rgb([20, 20, 20])
            }
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// Backdrops with no focus point (or one for an older backdrop) are found and get theirs;
    /// a second pass finds nothing; a backdrop that can't be read is recorded so it isn't tried
    /// again; a new backdrop makes the title a candidate again. Runs the SQL with rows. Needs
    /// `TACHYON_TEST_DATABASE_URL` (skipped with a note otherwise).
    #[tokio::test]
    async fn backdrops_get_their_focus_point_once() {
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
        let name = format!("tachyon_focus_{}", std::process::id());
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
        let dir = std::env::temp_dir().join(format!("tachyon-focus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let art = ArtStore::new(&dir).unwrap();
        let key = art.put(&picture()).await.unwrap();
        let good = tachyon_metadata::art::url_for(&key);

        let lib = cat
            .upsert_library("Movies", LibraryKind::Movies, &json!({}))
            .await
            .unwrap();
        let mut ids = Vec::new();
        for (n, meta) in [
            ("With a backdrop", json!({"backdrop": good})),
            ("No backdrop", json!({"poster": good})),
            (
                "Missing file",
                json!({"backdrop": "/api/v1/art/0123456789abcdef0123456789abcdef"}),
            ),
            (
                "Elsewhere",
                json!({"backdrop": "https://image.example/b.jpg"}),
            ),
            // a point for an older backdrop
            (
                "Replaced",
                json!({"backdrop": good, "backdropFocus": {"for": "/api/v1/art/old", "x": 0.1, "y": 0.1}}),
            ),
            // already done
            (
                "Done",
                json!({"backdrop": good, "backdropFocus": {"for": good, "x": 0.25, "y": 0.5}}),
            ),
        ] {
            let id = cat
                .upsert_movie(&NewTitle {
                    library_id: Some(lib),
                    year: Some(2000),
                    metadata: Some(meta),
                    ..NewTitle::new(n)
                })
                .await
                .unwrap();
            ids.push(id.0);
        }
        let focus = |id: i64| {
            let pool = cat.pool().clone();
            async move {
                sqlx::query_scalar::<_, Value>(
                    "SELECT coalesce(metadata->'backdropFocus', 'null'::jsonb) FROM titles WHERE id = $1",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };

        // four to look at: the new one, the replaced one, the missing file and the outside one
        assert_eq!(pass(&cat, &art, 10).await.unwrap(), 4);
        let f = focus(ids[0]).await;
        assert_eq!(f["for"], json!(good));
        assert_eq!(f["method"], "detail");
        let (x, y) = (f["x"].as_f64().unwrap(), f["y"].as_f64().unwrap());
        assert!(
            (0.72..0.86).contains(&x) && (0.25..0.45).contains(&y),
            "{f}"
        );
        assert_eq!(focus(ids[1]).await, Value::Null, "no backdrop: left alone");
        assert_eq!(
            focus(ids[2]).await,
            json!({"for": "/api/v1/art/0123456789abcdef0123456789abcdef"}),
            "unreadable: recorded with no point"
        );
        assert_eq!(
            focus(ids[3]).await,
            json!({"for": "https://image.example/b.jpg"})
        );
        assert_eq!(
            focus(ids[4]).await["for"],
            json!(good),
            "redone for the new backdrop"
        );
        assert_eq!(focus(ids[5]).await["x"], 0.25, "already done: untouched");
        assert_eq!(pass(&cat, &art, 10).await.unwrap(), 0, "nothing left");

        // a new backdrop on a done title: looked at again
        sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('backdrop', $2::text) WHERE id = $1")
            .bind(ids[5])
            .bind(good.clone())
            .execute(cat.pool())
            .await
            .unwrap();
        assert_eq!(
            pass(&cat, &art, 10).await.unwrap(),
            0,
            "same address: still done"
        );
        sqlx::query("UPDATE titles SET metadata = metadata || '{\"backdrop\": \"https://image.example/c.jpg\"}' WHERE id = $1")
            .bind(ids[5])
            .execute(cat.pool())
            .await
            .unwrap();
        assert_eq!(pass(&cat, &art, 10).await.unwrap(), 1);
        assert_eq!(
            focus(ids[5]).await,
            json!({"for": "https://image.example/c.jpg"})
        );

        let _ = std::fs::remove_dir_all(&dir);
        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
    }
}
