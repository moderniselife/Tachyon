//! Bonus material left loose in a film's folder ("Shadow of the Vampire (2000)/Comic Strip.mkv",
//! "…/Interview with producer Nicolas Cage.mkv") parses as a film of its own name. One file can't
//! tell: "Spirited Away (2001)/Sen to Chihiro no Kamikakushi.mkv" looks the same and is the film.
//! The folder can: when one of its files is the folder's film, the others with a bare name (no
//! year, no quality tags, no word of the film's title) are its extras, and are hidden the way a
//! replaced copy is (`state = 'dead'`, `suppressed`, so a rescan doesn't bring them back).

use std::collections::HashMap;

use sqlx::PgPool;
use tachyon_release_parser::{normalize_title, parse};

/// A file in a folder, as the catalog has it.
#[derive(Debug, Clone)]
pub struct Loose {
    pub id: i64,
    pub path: String,
    pub title_id: i64,
}

/// The files of one folder that are bonus material, given all the film files in it.
pub fn extras_in_folder(dir: &str, files: &[Loose]) -> Vec<i64> {
    if files.len() < 2
        || files
            .iter()
            .map(|f| f.title_id)
            .collect::<std::collections::HashSet<_>>()
            .len()
            < 2
    {
        return Vec::new();
    }
    let folder = parse(&format!("{dir}.mkv"));
    if folder.year.is_none() {
        return Vec::new();
    }
    let film = normalize_title(&folder.title);
    if film.is_empty() {
        return Vec::new();
    }
    let film_words: Vec<&str> = film.split_whitespace().collect();
    let keys: Vec<String> = files
        .iter()
        .map(|f| normalize_title(&parse(&f.path).title))
        .collect();
    if !keys.contains(&film) {
        return Vec::new();
    }
    files
        .iter()
        .zip(&keys)
        .filter(|(f, k)| {
            if **k == film || k.is_empty() {
                return false;
            }
            // The file's own name: bare words only.
            let name = f.path.rsplit('/').next().unwrap_or("");
            let own = parse(name);
            let words: Vec<&str> = k.split_whitespace().collect();
            own.year.is_none()
                && own.resolution.is_none()
                && own.source.is_none()
                && own.episodes.is_empty()
                && words.len() >= 2
                && !words.iter().any(|w| w.len() > 2 && film_words.contains(w))
        })
        .map(|(f, _)| f.id)
        .collect()
}

/// Hides the loose bonus files across the catalog. Returns how many were hidden.
pub async fn hide_loose_extras(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let rows: Vec<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT f.id, f.source_id, f.path, f.title_id FROM files f JOIN titles t ON t.id = f.title_id
         WHERE t.kind = 'movie' AND f.state = 'available' AND NOT f.suppressed",
    )
    .fetch_all(pool)
    .await?;
    let mut by_dir: HashMap<(i64, String), Vec<Loose>> = HashMap::new();
    for (id, source, path, title_id) in rows {
        let Some((dir, _)) = path.rsplit_once('/') else {
            continue;
        };
        by_dir
            .entry((source, dir.to_string()))
            .or_default()
            .push(Loose { id, path, title_id });
    }
    let hide: Vec<i64> = tokio::task::spawn_blocking(move || {
        by_dir
            .iter()
            .filter(|(_, fs)| fs.len() > 1)
            .flat_map(|((_, dir), fs)| extras_in_folder(dir, fs))
            .collect()
    })
    .await
    .unwrap_or_default();
    if hide.is_empty() {
        return Ok(0);
    }
    let r = sqlx::query("UPDATE files SET state = 'dead', suppressed = true WHERE id = ANY($1) AND state = 'available'").bind(&hide).execute(pool).await?;
    Ok(r.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: i64, path: &str, title_id: i64) -> Loose {
        Loose {
            id,
            path: path.into(),
            title_id,
        }
    }

    #[test]
    fn bonus_files_next_to_the_film_are_extras() {
        let dir = "movies/Shadow of the Vampire (2000) (1080p AMZN WEB-DL x265 HEVC 10bit EAC3 5.1 Ghost)";
        let files = [
            f(1, &format!("{dir}/Shadow of the Vampire (2000) (1080p AMZN WEB-DL x265 HEVC 10bit EAC3 5.1 Ghost).mkv"), 10),
            f(2, &format!("{dir}/Storyboard Comparison.mkv"), 11),
            f(3, &format!("{dir}/Interview with producer Nicolas Cage.mkv"), 12),
            f(4, &format!("{dir}/Comic Strip.mkv"), 13),
        ];
        let mut got = extras_in_folder(dir, &files);
        got.sort();
        assert_eq!(got, vec![2, 3, 4]);
    }

    #[test]
    fn a_lone_foreign_title_is_left_alone() {
        let dir = "movies/Spirited Away (2001)";
        assert!(extras_in_folder(
            dir,
            &[f(
                1,
                &format!("{dir}/Sen to Chihiro no Kamikakushi.mkv"),
                10
            )]
        )
        .is_empty());
    }

    #[test]
    fn without_the_film_itself_nothing_is_hidden() {
        let dir = "movies/Collection (2001)";
        let files = [
            f(1, &format!("{dir}/First Film Name.mkv"), 10),
            f(2, &format!("{dir}/Second Film Name.mkv"), 11),
        ];
        assert!(extras_in_folder(dir, &files).is_empty());
    }

    #[test]
    fn other_cuts_and_tagged_files_stay() {
        let dir = "movies/Blade Runner (1982)";
        let files = [
            f(1, &format!("{dir}/Blade.Runner.1982.1080p.BluRay.mkv"), 10),
            f(2, &format!("{dir}/Blade Runner The Final Cut.mkv"), 11),
            f(3, &format!("{dir}/Something.Else.2007.720p.mkv"), 12),
        ];
        assert!(extras_in_folder(dir, &files).is_empty());
    }
}
