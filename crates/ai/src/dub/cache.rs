//! What dubbing keeps on disk and in the `ai_dub_chunks` index: chunk transcripts (`stt`),
//! translated lines (`tx`), speech (`tts`) and finished audio segments (`seg`). Files live under
//! the dub cache folder; the index remembers sizes and when each was last used, so the oldest
//! can go when the folder passes its limit.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::Result;
use crate::service::AiService;

/// What goes first when the cache is over its limit. (`voice` and `predub` rows are tiny
/// records, not files to trim: voices are removed by a purge, markers with their dub.)
pub const KINDS_OLDEST_FIRST: [&str; 5] = ["ref", "seg", "tts", "tx", "stt"];

pub fn hash_hex(parts: &[&str], bytes: usize) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    hex::encode(&h.finalize()[..bytes])
}

/// The key of a film's audio track (what speech-to-text hears).
pub fn track_key(file_key: &str, audio_stream: Option<i32>) -> String {
    hash_hex(
        &[
            file_key,
            &audio_stream.map(|s| s.to_string()).unwrap_or_default(),
        ],
        10,
    )
}

/// The key of one dub: a film's audio track, a language and a voice.
pub fn dub_key(file_key: &str, audio_stream: Option<i32>, lang: &str, voice: &str) -> String {
    hash_hex(
        &[
            file_key,
            &audio_stream.map(|s| s.to_string()).unwrap_or_default(),
            lang,
            voice,
        ],
        10,
    )
}

/// Where a spoken line is kept: shared by every film, by language, voice and words.
/// `(path relative to the dub folder, index key, index number)`.
pub fn tts_entry(lang: &str, voice: &str, text: &str) -> (String, String, i32) {
    let voice_key = hash_hex(&[lang, voice], 6);
    let text_hash = hash_hex(&[text], 12);
    let idx = i32::from_be_bytes(
        hex::decode(&text_hash[..8]).unwrap()[..4]
            .try_into()
            .unwrap(),
    );
    (format!("tts/{voice_key}/{text_hash}.wav"), voice_key, idx)
}

pub async fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        tokio::fs::create_dir_all(d).await?;
    }
    let tmp = path.with_extension(format!("tmp{}", rand::random::<u32>()));
    tokio::fs::write(&tmp, data).await?;
    tokio::fs::rename(&tmp, path).await
}

impl AiService {
    /// Note a file in the cache index (a replacement of the same entry counts as new).
    pub async fn dub_index_put(&self, key: &str, kind: &str, idx: i32, path: &str, bytes: i64) {
        let r = sqlx::query(
            "INSERT INTO ai_dub_chunks (key, kind, idx, path, bytes) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (key, kind, idx) DO UPDATE SET path = EXCLUDED.path, bytes = EXCLUDED.bytes, last_used_at = now()",
        )
        .bind(key)
        .bind(kind)
        .bind(idx)
        .bind(path)
        .bind(bytes)
        .execute(&self.pool)
        .await;
        if let Err(e) = r {
            tracing::warn!("dub cache index: {e}");
        }
    }

    /// Something in the cache was used just now.
    pub async fn dub_index_touch(&self, key: &str, kind: &str, idx: i32) {
        let _ = sqlx::query("UPDATE ai_dub_chunks SET last_used_at = now() WHERE key = $1 AND kind = $2 AND idx = $3")
            .bind(key)
            .bind(kind)
            .bind(idx)
            .execute(&self.pool)
            .await;
    }

    /// Delete every voice this server made at the text-to-speech provider (cloned from a
    /// film's own audio), as listed by the `voice` rows of the index. `dir` is the dub folder.
    pub(crate) async fn delete_cloned_voices(&self, dir: &Path) {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT path FROM ai_dub_chunks WHERE kind = 'voice'")
                .fetch_all(&self.pool)
                .await
                .unwrap_or_default();
        if rows.is_empty() {
            return;
        }
        let s = self.settings();
        let client = crate::tts::TtsClient::new(self.http.clone(), &s).ok();
        for (path,) in rows {
            if path.contains("..") || path.starts_with('/') {
                continue;
            }
            let id = tokio::fs::read(dir.join(&path))
                .await
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["voiceId"].as_str().map(str::to_owned));
            let (Some(id), Some(c)) = (id, &client) else {
                continue;
            };
            if let Err(e) = crate::tts::CloneVoice::delete_voice(c, &id).await {
                tracing::warn!("could not delete a cloned voice at the provider: {e}");
            }
        }
    }

    /// Remove the least recently used cached files until the cache is within `cacheGb`:
    /// finished segments first (cheap to make again), then speech, translations and last the
    /// speech-to-text transcripts (the most expensive to redo). Returns `(files, bytes)` removed.
    pub async fn evict_dub_cache(&self) -> Result<(i64, i64)> {
        let limit = (self.settings().dubbing.cache_gb as i64).saturating_mul(1_000_000_000);
        let (_, mut total) = self.dub_cache_stats().await?;
        let (mut files, mut freed) = (0i64, 0i64);
        let dir = self.dub_cache_dir();
        'kinds: for kind in KINDS_OLDEST_FIRST {
            while total > limit {
                let rows: Vec<(String, i32, String, i64)> = sqlx::query_as(
                    "SELECT key, idx, path, bytes FROM ai_dub_chunks WHERE kind = $1 ORDER BY last_used_at LIMIT 200",
                )
                .bind(kind)
                .fetch_all(&self.pool)
                .await?;
                if rows.is_empty() {
                    continue 'kinds;
                }
                for (key, idx, path, bytes) in rows {
                    if total <= limit {
                        break 'kinds;
                    }
                    // paths are relative: never follow one out of the folder
                    if !path.contains("..") && !path.starts_with('/') {
                        let _ = tokio::fs::remove_file(dir.join(&path)).await;
                    }
                    sqlx::query(
                        "DELETE FROM ai_dub_chunks WHERE key = $1 AND kind = $2 AND idx = $3",
                    )
                    .bind(&key)
                    .bind(kind)
                    .bind(idx)
                    .execute(&self.pool)
                    .await?;
                    // a dub that lost its speech or text is no longer fully pre-dubbed
                    if kind == "tts" || kind == "tx" {
                        self.forget_pre_dub(&key).await;
                    }
                    total -= bytes;
                    freed += bytes;
                    files += 1;
                }
            }
        }
        if files > 0 {
            tracing::info!(files, freed, "dub cache trimmed");
        }
        Ok((files, freed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_differ_by_what_they_depend_on() {
        let a = dub_key("f", Some(1), "es", "v");
        assert_ne!(a, dub_key("f", Some(2), "es", "v"));
        assert_ne!(a, dub_key("f", Some(1), "ar-EG", "v"));
        assert_ne!(a, dub_key("f", Some(1), "es", "w"));
        assert_ne!(a, dub_key("g", Some(1), "es", "v"));
        // speech-to-text does not depend on language or voice
        assert_eq!(track_key("f", Some(1)), track_key("f", Some(1)));
        let (p1, k1, i1) = tts_entry("es", "v", "hola");
        let (p2, k2, i2) = tts_entry("es", "v", "hola");
        assert_eq!((&p1, &k1, i1), (&p2, &k2, i2));
        assert_ne!(p1, tts_entry("es", "w", "hola").0);
        assert_ne!(p1, tts_entry("es", "v", "adios").0);
        assert!(p1.starts_with("tts/") && p1.ends_with(".wav") && !p1.contains(".."));
    }
}
