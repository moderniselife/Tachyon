//! Merging two titles into one (the admin's Merge, and automatic merges of titles that turn out
//! to be the same TMDB film or show).

use sqlx::{Postgres, Transaction};

/// Move everything of `from` onto `into` and delete `from`; children are merged by number.
pub fn merge_titles<'a>(
    tx: &'a mut Transaction<'_, Postgres>,
    from: i64,
    into: i64,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), sqlx::Error>> + Send + 'a>> {
    Box::pin(async move {
        sqlx::query("UPDATE files SET title_id = $2 WHERE title_id = $1")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE trickplay SET title_id = $2 WHERE title_id = $1")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE play_history SET title_id = $2 WHERE title_id = $1")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE playlist_items SET title_id = $2 WHERE title_id = $1")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE media_markers SET title_id = $2 WHERE title_id = $1 AND NOT EXISTS (SELECT 1 FROM media_markers WHERE title_id = $2)").bind(from).bind(into).execute(&mut **tx).await?;
        // Watch state: the furthest progress, played if either was, plays added up.
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played, updated_at)
             SELECT profile_id, $2, position_ms, played, play_count, last_played, updated_at FROM watch_state WHERE title_id = $1
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = GREATEST(watch_state.position_ms, EXCLUDED.position_ms),
                 played = watch_state.played OR EXCLUDED.played,
                 play_count = watch_state.play_count + EXCLUDED.play_count,
                 last_played = GREATEST(watch_state.last_played, EXCLUDED.last_played),
                 updated_at = GREATEST(watch_state.updated_at, EXCLUDED.updated_at)",
        )
        .bind(from)
        .bind(into)
        .execute(&mut **tx)
        .await?;
        for table in ["user_favorites", "user_watchlist"] {
            sqlx::query(&format!("INSERT INTO {table} (profile_id, title_id, created_at) SELECT profile_id, $2, created_at FROM {table} WHERE title_id = $1 ON CONFLICT DO NOTHING"))
                .bind(from)
                .bind(into)
                .execute(&mut **tx)
                .await?;
        }
        sqlx::query("INSERT INTO user_ratings (profile_id, title_id, rating, rated_at) SELECT profile_id, $2, rating, rated_at FROM user_ratings WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO profile_editions (profile_id, title_id, edition, chosen_at) SELECT profile_id, $2, edition, chosen_at FROM profile_editions WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO collection_items (collection_id, title_id, position, added_at) SELECT collection_id, $2, position, added_at FROM collection_items WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        // Seasons and episodes: same number merges, otherwise it moves over.
        let children: Vec<(i64, String, Option<i32>, Option<i32>)> = sqlx::query_as("SELECT id, kind, season_number, episode_number FROM titles WHERE parent_id = $1 ORDER BY id").bind(from).fetch_all(&mut **tx).await?;
        for (child, kind, season, episode) in children {
            let twin: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM titles WHERE parent_id = $1 AND kind = $2 AND season_number IS NOT DISTINCT FROM $3 AND episode_number IS NOT DISTINCT FROM $4",
            )
            .bind(into)
            .bind(&kind)
            .bind(season)
            .bind(episode)
            .fetch_optional(&mut **tx)
            .await?;
            match twin {
                Some(t) => merge_titles(tx, child, t).await?,
                None => {
                    sqlx::query("UPDATE titles SET parent_id = $2 WHERE id = $1")
                        .bind(child)
                        .bind(into)
                        .execute(&mut **tx)
                        .await?;
                }
            }
        }
        sqlx::query("UPDATE ai_proposals SET current_title_id = $2 WHERE current_title_id = $1")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        // pending review proposals that pointed at the title going away now point at the survivor
        sqlx::query("UPDATE ai_proposals SET proposal = jsonb_set(proposal, '{titleId}', to_jsonb($2::bigint)) WHERE status = 'pending' AND proposal->>'titleId' = $1::text")
            .bind(from)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM titles WHERE id = $1")
            .bind(from)
            .execute(&mut **tx)
            .await?;
        Ok(())
    })
}

/// A show that holds a single episode which is really another version of the film `movie`:
/// the episode's files and watch state move onto the film, and the season and show are removed.
pub async fn merge_titles_into_movie(
    tx: &mut Transaction<'_, Postgres>,
    show: i64,
    episode: i64,
    movie: i64,
) -> Result<(), sqlx::Error> {
    let season: Option<i64> = sqlx::query_scalar("SELECT parent_id FROM titles WHERE id = $1")
        .bind(episode)
        .fetch_one(&mut **tx)
        .await?;
    merge_titles(tx, episode, movie).await?;
    if let Some(season) = season {
        sqlx::query("DELETE FROM titles WHERE id = $1")
            .bind(season)
            .execute(&mut **tx)
            .await?;
    }
    // what is left of the show (favourites, ratings) goes to the film too
    merge_titles(tx, show, movie).await
}
