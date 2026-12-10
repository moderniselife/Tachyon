//! Track lyrics: the embedded tag, a sidecar `.lrc`/`.txt` next to the file, then LRCLIB
//! (free, no key; switch off with the `lyrics` setting `{"online": false}`). Results and misses
//! are cached in `music_lyrics`; a miss is retried online after 30 days.

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    /// Time-synced lines, in order.
    pub synced: Option<Vec<Line>>,
    pub plain: Option<String>,
    /// `embedded`, `sidecar` or `lrclib`; null when nothing was found.
    pub source: Option<String>,
    pub instrumental: bool,
}

impl Lyrics {
    fn found(&self) -> bool {
        self.synced.is_some() || self.plain.is_some() || self.instrumental
    }
}

/// Parses LRC text. Returns `None` when it has no timestamped lines. Handles several stamps per
/// line (`[00:12.00][01:30.50]chorus`), `[mm:ss]`, `[mm:ss.xx]`, `[mm:ss:xx]` and `[offset:+/-ms]`,
/// and drops ID tags (`[ar:...]`). Enhanced word stamps (`<00:12.30>`) are stripped.
pub fn parse_lrc(text: &str) -> Option<Vec<Line>> {
    let mut offset = 0i64;
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(body) = rest.strip_prefix('[') {
            let Some(end) = body.find(']') else { break };
            let tag = &body[..end];
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse().unwrap_or(0);
            } else if let Some(ms) = stamp_ms(tag) {
                stamps.push(ms);
            }
            rest = &body[end + 1..];
        }
        if stamps.is_empty() {
            continue;
        }
        let text = strip_word_stamps(rest).trim().to_string();
        for ms in stamps {
            // A positive offset shifts lyrics earlier.
            out.push(Line {
                ms: (ms - offset).max(0),
                text: text.clone(),
            });
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort_by_key(|l| l.ms);
    Some(out)
}

fn stamp_ms(tag: &str) -> Option<i64> {
    let (m, rest) = tag.split_once(':')?;
    let m: i64 = m.trim().parse().ok()?;
    let (s, frac) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let s: i64 = s.trim().parse().ok()?;
    if s >= 60 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 100,
        2 => frac.parse::<i64>().ok()? * 10,
        _ => frac[..3].parse::<i64>().ok()?,
    };
    Some(m * 60_000 + s * 1000 + frac_ms)
}

fn strip_word_stamps(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        match rest[i..].find('>') {
            Some(j) if stamp_ms(&rest[i + 1..i + j]).is_some() => rest = &rest[i + j + 1..],
            _ => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Lyrics from a text blob (a tag or sidecar): synced when it is LRC, else plain.
pub fn from_text(text: &str, source: &str) -> Option<Lyrics> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return None;
    }
    let synced = parse_lrc(text);
    let plain = match &synced {
        Some(lines) => {
            let p = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            Some(p.trim().to_string()).filter(|p| !p.is_empty())
        }
        None => Some(text.to_string()),
    };
    Some(Lyrics {
        synced,
        plain,
        source: Some(source.into()),
        instrumental: false,
    })
}

/// Sidecar paths to try for a track, most specific first.
pub fn sidecar_paths(path: &str) -> Vec<String> {
    let stem = match path.rfind('.') {
        Some(i) if i > path.rfind('/').map_or(0, |s| s + 1) => &path[..i],
        _ => path,
    };
    vec![
        format!("{stem}.lrc"),
        format!("{stem}.LRC"),
        format!("{stem}.txt"),
    ]
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    online: Option<bool>,
    lrclib_url: Option<String>,
}

async fn settings(pool: &PgPool) -> Settings {
    let v: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'lyrics'")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub struct Track<'a> {
    pub file_id: i64,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration_ms: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibAnswer {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

/// Looks a track up on LRCLIB. `Ok(None)` is a definite miss; `Err` a transient failure (not cached).
async fn lrclib(base: &str, t: &Track<'_>) -> Result<Option<Lyrics>, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!(
            "Tachyon/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/moderniselife/Tachyon)"
        ))
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let mut q: Vec<(&str, String)> = vec![
        ("artist_name", t.artist.to_string()),
        ("track_name", t.title.to_string()),
    ];
    if !t.album.is_empty() {
        q.push(("album_name", t.album.to_string()));
    }
    if let Some(d) = t.duration_ms.filter(|d| *d > 0) {
        q.push(("duration", ((d + 500) / 1000).to_string()));
    }
    let res = client
        .get(format!("{}/api/get", base.trim_end_matches('/')))
        .query(&q)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(format!("lrclib answered {}", res.status()));
    }
    let body = res.bytes().await.map_err(|e| e.to_string())?;
    let a: LrclibAnswer = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    if a.instrumental {
        return Ok(Some(Lyrics {
            source: Some("lrclib".into()),
            instrumental: true,
            ..Default::default()
        }));
    }
    let synced = a.synced_lyrics.as_deref().and_then(parse_lrc);
    let plain = a
        .plain_lyrics
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());
    if synced.is_none() && plain.is_none() {
        return Ok(None);
    }
    Ok(Some(Lyrics {
        synced,
        plain,
        source: Some("lrclib".into()),
        instrumental: false,
    }))
}

async fn store(pool: &PgPool, file_id: i64, l: &Lyrics) {
    let synced = l
        .synced
        .as_ref()
        .map(|s| serde_json::to_value(s).unwrap_or_default());
    let _ = sqlx::query(
        "INSERT INTO music_lyrics (file_id, synced, plain, source, instrumental, fetched_at) VALUES ($1, $2, $3, $4, $5, now())
         ON CONFLICT (file_id) DO UPDATE SET synced = $2, plain = $3, source = $4, instrumental = $5, fetched_at = now()",
    )
    .bind(file_id)
    .bind(synced)
    .bind(&l.plain)
    .bind(&l.source)
    .bind(l.instrumental)
    .execute(pool)
    .await;
}

/// Lyrics for a track. `tag` is the embedded lyrics tag; `sidecar` reads a sibling file's text.
pub async fn resolve<F, Fut>(
    pool: &PgPool,
    t: &Track<'_>,
    tag: Option<&str>,
    path: &str,
    sidecar: F,
) -> Lyrics
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Option<String>>,
{
    type Cached = (
        Option<serde_json::Value>,
        Option<String>,
        Option<String>,
        bool,
        bool,
    );
    let cached: Option<Cached> = sqlx::query_as(
        "SELECT synced, plain, source, instrumental, fetched_at < now() - interval '30 days' FROM music_lyrics WHERE file_id = $1",
    )
    .bind(t.file_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let mut stale_miss = false;
    if let Some((synced, plain, source, instrumental, stale)) = cached {
        let l = Lyrics {
            synced: synced.and_then(|v| serde_json::from_value(v).ok()),
            plain,
            source,
            instrumental,
        };
        if l.found() || !stale {
            return l;
        }
        stale_miss = true;
    }
    // Local sources first: a tag that is LRC beats an online lookup.
    let local = tag.and_then(|t| from_text(t, "embedded"));
    if let Some(l) = local.as_ref().filter(|l| l.synced.is_some()) {
        store(pool, t.file_id, l).await;
        return l.clone();
    }
    if !stale_miss {
        for p in sidecar_paths(path) {
            if let Some(l) = sidecar(p.clone())
                .await
                .and_then(|text| from_text(&text, "sidecar"))
            {
                if l.synced.is_some() || local.is_none() {
                    store(pool, t.file_id, &l).await;
                    return l;
                }
            }
        }
    }
    let s = settings(pool).await;
    if s.online.unwrap_or(true) && !t.title.is_empty() {
        let base = s.lrclib_url.as_deref().unwrap_or("https://lrclib.net");
        match lrclib(base, t).await {
            Ok(Some(l)) => {
                // Keep a plain embedded tag unless LRCLIB has timing.
                let pick = if l.synced.is_some() || l.instrumental || local.is_none() {
                    l
                } else {
                    local.clone().unwrap_or(l)
                };
                store(pool, t.file_id, &pick).await;
                return pick;
            }
            Ok(None) => {}
            Err(e) => {
                tracing::debug!(error = %e, track = t.file_id, "lyrics lookup failed");
                return local.unwrap_or_default();
            }
        }
    }
    let l = local.unwrap_or_default();
    store(pool, t.file_id, &l).await;
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_with_multi_stamps_offsets_and_tags() {
        let lrc = "[ar:Someone]\n[offset:+500]\n[00:12.00][01:30.5]Chorus <00:12.30>line\n[00:05]Intro\n\nnot a lyric line\n[1:02:03]x";
        let l = parse_lrc(lrc).unwrap();
        assert_eq!(
            l.iter()
                .map(|l| (l.ms, l.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (4_500, "Intro"),
                (11_500, "Chorus line"),
                (61_530, "x"),
                (90_000, "Chorus line")
            ]
        );
        assert!(parse_lrc("just some words\nno stamps").is_none());
        assert_eq!(parse_lrc("[00:01.234]a").unwrap()[0].ms, 1_234);
        assert!(parse_lrc("[00:61.00]bad").is_none());
    }

    #[test]
    fn text_becomes_synced_or_plain() {
        let s = from_text("\u{feff}[00:01.00]Hello\n[00:02.00]World", "sidecar").unwrap();
        assert_eq!(s.plain.as_deref(), Some("Hello\nWorld"));
        assert_eq!(s.synced.unwrap().len(), 2);
        let p = from_text("Hello\nWorld\n", "embedded").unwrap();
        assert!(p.synced.is_none());
        assert_eq!(p.plain.as_deref(), Some("Hello\nWorld"));
        assert!(from_text("  \n", "embedded").is_none());
    }

    #[test]
    fn sidecar_candidates() {
        assert_eq!(sidecar_paths("a/b.c/Song.flac")[0], "a/b.c/Song.lrc");
        assert_eq!(sidecar_paths("a/b.c/Song")[0], "a/b.c/Song.lrc");
    }
}
