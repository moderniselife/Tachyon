//! Natural-language features: a sentence → smart-collection rules (search and the collection
//! editor), and spoiler-free "previously on" recaps.

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::config::Feature;
use crate::error::AiError;
use crate::service::AiService;

pub const SORTS: [&str; 6] = ["added", "title", "year", "year-asc", "rating", "random"];

/// What the rules JSON may contain (the schema in `docs/api.md`, "Collection rules").
pub const RULES_DOC: &str = r#"Rules object (every key optional, all must hold):
"kind": "movie" | "show"
"genres": [string]  (any of; use the genre names offered below)
"yearMin": int, "yearMax": int
"ratingMin": number 0-10, "ratingMax": number 0-10
"addedWithinDays": int
"networks": [string]  (any network or studio)
"keywords": [string]  (any, matched in keywords, genres, name or overview)
"status": [string]  (TMDB status such as "Ended", "Returning Series")
"watched": "watched" | "unwatched" | "in-progress"  (for the person asking; "we haven't seen" = "unwatched")
"titleRegex": string  (case-insensitive regex on the name)
"tmdbCollection": string
"sort": "added" | "title" | "year" | "year-asc" | "rating" | "random"
"limit": int 1-500"#;

pub fn rules_system(today: &str, genres: &[String]) -> String {
    format!(
        "You turn a sentence about what someone wants to watch into filter rules for a media library. Today is {today}.\n{RULES_DOC}\n\
Known genres in this library: {}.\n\
Answer with ONLY one JSON object: {{\"rules\": {{...}}, \"name\": \"<short collection name, 2-4 words>\", \"explanation\": \"<one short line saying what the rules do>\"}}.\n\
Use only the keys above; leave out anything the sentence does not ask for; decades like \"90s\" mean yearMin 1990 and yearMax 1999. Do not invent a \"library\" key.",
        if genres.is_empty() { "(unknown)".to_owned() } else { genres.join(", ") }
    )
}

fn str_list(v: &Value, k: &str) -> Result<Value, String> {
    let a = v
        .as_array()
        .ok_or_else(|| format!("{k} must be a list of text"))?;
    if a.len() > 50 {
        return Err(format!("{k} has too many entries"));
    }
    let mut out = vec![];
    for x in a {
        let s = x
            .as_str()
            .ok_or_else(|| format!("{k} must be a list of text"))?
            .trim();
        if s.is_empty() || s.len() > 100 {
            return Err(format!("{k} has an empty or over-long entry"));
        }
        out.push(json!(s));
    }
    Ok(Value::Array(out))
}

fn int_in(v: &Value, k: &str, lo: i64, hi: i64) -> Result<Value, String> {
    let n = v
        .as_i64()
        .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        .ok_or_else(|| format!("{k} must be a whole number"))?;
    if !(lo..=hi).contains(&n) {
        return Err(format!("{k} must be between {lo} and {hi}"));
    }
    Ok(json!(n))
}

/// Check the model's rules object key by key and return the cleaned object. Unknown keys,
/// wrong types and out-of-range values are errors (so the model can be asked to repair them).
pub fn validate_rules(v: &Value) -> Result<Value, String> {
    let o = v.as_object().ok_or("rules must be a JSON object")?;
    let mut out = Map::new();
    for (k, x) in o {
        if x.is_null() {
            continue;
        }
        let clean = match k.as_str() {
            "kind" => match x.as_str() {
                Some(s @ ("movie" | "show")) => json!(s),
                _ => return Err("kind must be \"movie\" or \"show\"".into()),
            },
            "genres" | "networks" | "keywords" | "status" => {
                let l = str_list(x, k)?;
                if l.as_array().is_some_and(Vec::is_empty) {
                    continue;
                }
                l
            }
            "yearMin" | "yearMax" => int_in(x, k, 1870, 2100)?,
            "addedWithinDays" => int_in(x, k, 0, 36_500)?,
            "limit" => int_in(x, k, 1, 500)?,
            "ratingMin" | "ratingMax" => {
                let n = x.as_f64().ok_or_else(|| format!("{k} must be a number"))?;
                if !(0.0..=10.0).contains(&n) {
                    return Err(format!("{k} must be between 0 and 10"));
                }
                json!(n)
            }
            "watched" => match x.as_str() {
                Some(s @ ("watched" | "unwatched" | "in-progress")) => json!(s),
                _ => return Err("watched must be watched, unwatched or in-progress".into()),
            },
            "sort" => match x.as_str() {
                Some(s) if SORTS.contains(&s) => json!(s),
                _ => return Err(format!("sort must be one of {}", SORTS.join(", "))),
            },
            "titleRegex" | "tmdbCollection" => {
                let s = x
                    .as_str()
                    .ok_or_else(|| format!("{k} must be text"))?
                    .trim();
                if s.is_empty() {
                    continue;
                }
                if s.len() > 200 {
                    return Err(format!("{k} is too long"));
                }
                json!(s)
            }
            "library" => continue, // the model cannot know library ids
            other => return Err(format!("unknown rule {other}")),
        };
        out.insert(k.clone(), clean);
    }
    if let (Some(a), Some(b)) = (
        out.get("yearMin").and_then(Value::as_i64),
        out.get("yearMax").and_then(Value::as_i64),
    ) {
        if a > b {
            return Err("yearMin is after yearMax".into());
        }
    }
    Ok(Value::Object(out))
}

#[derive(Debug, Clone, PartialEq)]
pub struct NlRules {
    pub rules: Value,
    pub name: String,
    pub explanation: String,
}

/// The model's `{rules, name, explanation}` answer, with `extra` (the caller's own checks,
/// e.g. the typed `Rules::validate`) applied to the cleaned rules.
pub fn parse_rules_answer(
    v: &Value,
    extra: &dyn Fn(&Value) -> Result<(), String>,
) -> Result<NlRules, String> {
    let rules_v = v.get("rules").unwrap_or(v);
    let rules = validate_rules(rules_v)?;
    extra(&rules)?;
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim().chars().take(60).collect::<String>())
        .unwrap_or_default();
    let explanation = v
        .get("explanation")
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    Ok(NlRules {
        rules,
        name,
        explanation: explanation.chars().take(300).collect(),
    })
}

impl AiService {
    /// A sentence → rules, validated (twice if the first answer is unusable).
    pub async fn sentence_to_rules(
        &self,
        f: Feature,
        sentence: &str,
        genres: &[String],
        extra: &(dyn Fn(&Value) -> Result<(), String> + Sync),
    ) -> Result<NlRules, AiError> {
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let system = rules_system(&today, genres);
        let user: String = sentence.trim().chars().take(500).collect();
        self.complete_json(f, &system, &user, 600, 2, |v| parse_rules_answer(v, extra))
            .await
    }

    /// The "previously on" recap of an episode for a profile, built only from the overviews of
    /// episodes of the same show that profile has watched (so nothing unwatched is spoiled).
    /// `None` when there is nothing watched to recap. Cached per profile and episode.
    pub async fn recap(
        &self,
        profile: i64,
        episode: i64,
    ) -> Result<Option<(String, bool)>, AiError> {
        let ep = sqlx::query(
            "SELECT e.name, e.season_number AS _s, se.season_number AS season, e.episode_number AS number, sh.id AS show_id, sh.name AS show_name
             FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id WHERE e.id = $1 AND e.kind = 'episode'",
        )
        .bind(episode)
        .fetch_optional(&self.pool)
        .await?;
        let Some(ep) = ep else { return Ok(None) };
        let (season, number): (i32, i32) = (ep.get("season"), ep.get("number"));
        let (show_id, show_name): (i64, String) = (ep.get("show_id"), ep.get("show_name"));
        let rows = sqlx::query(
            "SELECT se.season_number AS season, e.episode_number AS number, e.name, e.overview FROM titles e
             JOIN titles se ON se.id = e.parent_id JOIN watch_state w ON w.title_id = e.id AND w.profile_id = $2 AND w.played
             WHERE se.parent_id = $1 AND e.kind = 'episode' AND (se.season_number, e.episode_number) < ($3, $4)
             ORDER BY se.season_number DESC, e.episode_number DESC LIMIT 8",
        )
        .bind(show_id)
        .bind(profile)
        .bind(season)
        .bind(number)
        .fetch_all(&self.pool)
        .await?;
        let mut seen: Vec<(i32, i32, String, String)> = rows
            .into_iter()
            .filter_map(|r| {
                Some((
                    r.get("season"),
                    r.get("number"),
                    r.get::<String, _>("name"),
                    r.get::<Option<String>, _>("overview")
                        .filter(|o| !o.trim().is_empty())?,
                ))
            })
            .collect();
        seen.reverse();
        if seen.is_empty() {
            return Ok(None);
        }
        let input: String = seen
            .iter()
            .map(|(s, e, n, o)| format!("S{s:02}E{e:02} \"{n}\": {o}"))
            .collect::<Vec<_>>()
            .join("\n");
        let hash = hex::encode(
            &Sha256::digest(format!("{show_name}\0{season}\0{number}\0{input}").as_bytes())[..12],
        );
        let cached: Option<(String, String)> = sqlx::query_as(
            "SELECT input_hash, text FROM ai_recaps WHERE profile_id = $1 AND title_id = $2",
        )
        .bind(profile)
        .bind(episode)
        .fetch_optional(&self.pool)
        .await?;
        if let Some((h, text)) = &cached {
            if *h == hash {
                return Ok(Some((text.clone(), true)));
            }
        }
        let system = "You write short \"Previously on\" recaps for a TV show, in the style of a TV recap voice-over. \
Use ONLY the episode summaries the user gives you: they are everything this viewer has seen. Do not add facts, names or events that are not in them, \
do not guess what happens next, and never mention anything about the episode they are about to watch. 3 to 5 sentences, plain text, no headings, no bullet points, no preamble.";
        let user = format!("Show: {show_name}\nThe viewer is about to watch season {season}, episode {number}.\nEpisodes they have watched, in order:\n{input}");
        let c = self
            .complete(
                Feature::Recap,
                &crate::provider::LlmRequest {
                    system,
                    user: &user,
                    max_tokens: 400,
                    json: false,
                    images: &[],
                },
            )
            .await?;
        let text = c.text.trim().to_owned();
        sqlx::query("INSERT INTO ai_recaps (profile_id, title_id, input_hash, text) VALUES ($1, $2, $3, $4) ON CONFLICT (profile_id, title_id) DO UPDATE SET input_hash = EXCLUDED.input_hash, text = EXCLUDED.text, created_at = now()")
            .bind(profile)
            .bind(episode)
            .bind(&hash)
            .bind(&text)
            .execute(&self.pool)
            .await?;
        Ok(Some((text, false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_rules_pass_and_are_cleaned() {
        let v = validate_rules(&json!({"kind": "movie", "genres": ["Crime", "Thriller"], "yearMin": 1990, "yearMax": 1999, "watched": "unwatched", "keywords": [], "library": 3, "sort": "rating", "ratingMin": 6.5, "limit": 50, "titleRegex": null})).unwrap();
        assert_eq!(
            v,
            json!({"kind": "movie", "genres": ["Crime", "Thriller"], "yearMin": 1990, "yearMax": 1999, "watched": "unwatched", "sort": "rating", "ratingMin": 6.5, "limit": 50})
        );
    }

    #[test]
    fn invalid_rules_are_named() {
        let bad = |v: Value| validate_rules(&v).unwrap_err();
        assert!(bad(json!({"kind": "anime"})).contains("kind"));
        assert!(bad(json!({"genres": "Crime"})).contains("genres"));
        assert!(bad(json!({"yearMin": 1999, "yearMax": 1990})).contains("after"));
        assert!(bad(json!({"sort": "popularity"})).contains("sort"));
        assert!(bad(json!({"watched": "maybe"})).contains("watched"));
        assert!(bad(json!({"magic": 1})).contains("unknown rule magic"));
        assert!(bad(json!({"limit": 5000})).contains("limit"));
        assert!(bad(json!({"ratingMin": 11})).contains("ratingMin"));
        assert!(bad(json!([1])).contains("object"));
    }

    #[test]
    fn answer_with_wrapper_and_extra_checks() {
        let ok = parse_rules_answer(&json!({"rules": {"genres": ["Crime"]}, "name": "Heists", "explanation": "Crime films.\nOnly."}), &|_| Ok(())).unwrap();
        assert_eq!(
            (ok.name.as_str(), ok.explanation.as_str()),
            ("Heists", "Crime films. Only.")
        );
        // a bare rules object is accepted too
        assert!(parse_rules_answer(&json!({"kind": "show"}), &|_| Ok(())).is_ok());
        assert_eq!(
            parse_rules_answer(&json!({"rules": {"kind": "show"}}), &|_| Err(
                "typed check failed".into()
            ))
            .unwrap_err(),
            "typed check failed"
        );
    }
}
