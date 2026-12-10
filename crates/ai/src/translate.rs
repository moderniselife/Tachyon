//! Translating subtitle cues through the LLM: batches of cues in, strict JSON out, counts and
//! numbering validated, mismatches retried, then split, then left untranslated.

use std::ops::Range;

use serde_json::{json, Value};

use crate::json;
use crate::vtt::Cue;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_cues: usize,
    pub max_chars: usize,
    /// The first batch is small so the first translated cues show up quickly.
    pub first_cues: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_cues: 40,
            max_chars: 6000,
            first_cues: 15,
        }
    }
}

/// Split `cues` into consecutive batches within the limits.
pub fn make_batches(cues: &[Cue], lim: Limits) -> Vec<Range<usize>> {
    let mut out = vec![];
    let (mut start, mut chars) = (0usize, 0usize);
    for (i, c) in cues.iter().enumerate() {
        let cap = if out.is_empty() {
            lim.first_cues
        } else {
            lim.max_cues
        };
        let len = c.text.chars().count() + 24;
        if i > start && (i - start >= cap || chars + len > lim.max_chars) {
            out.push(start..i);
            start = i;
            chars = 0;
        }
        chars += len;
    }
    if start < cues.len() {
        out.push(start..cues.len());
    }
    out
}

pub fn system_prompt(target: &str, source: Option<&str>) -> String {
    let from = source.map(|s| format!("from {s} ")).unwrap_or_default();
    format!(
        "You translate film and TV subtitles {from}into {target}. \
The user message is a JSON array of objects {{\"n\": <number>, \"t\": <subtitle text>}}. \
Answer with ONLY a JSON array of the same length and order, each object {{\"n\": <the same number>, \"t\": <the translation>}}. \
Rules: keep every n unchanged; never merge, split, drop or add items; keep line breaks (\\n) and inline tags such as <i> and </i> where they are; \
translate meaning and tone naturally, keep names; do not explain, do not add notes, no text outside the JSON."
    )
}

/// The user message for `cues[range]`: numbering is the global cue number (1-based).
pub fn user_prompt(cues: &[Cue], range: Range<usize>, extra: Option<&str>) -> String {
    let items: Vec<Value> = range
        .map(|i| json!({ "n": i + 1, "t": cues[i].text }))
        .collect();
    let mut s = Value::Array(items).to_string();
    if let Some(e) = extra {
        s.push_str("\n\n");
        s.push_str(e);
    }
    s
}

/// The translations in an answer, checked against the numbers asked for.
pub fn parse_answer(text: &str, expected: &[usize]) -> Result<Vec<String>, String> {
    let v = json::extract(text).ok_or("the answer is not JSON")?;
    let arr = match &v {
        Value::Array(a) => a,
        Value::Object(o) => o
            .get("cues")
            .or_else(|| o.get("subtitles"))
            .and_then(Value::as_array)
            .ok_or("the answer is not a JSON array")?,
        _ => return Err("the answer is not a JSON array".into()),
    };
    if arr.len() != expected.len() {
        return Err(format!(
            "expected {} items but got {}",
            expected.len(),
            arr.len()
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (item, want) in arr.iter().zip(expected) {
        let n = item
            .get("n")
            .and_then(|n| {
                n.as_u64()
                    .or_else(|| n.as_str().and_then(|s| s.parse().ok()))
            })
            .ok_or("an item has no number n")?;
        if n as usize != *want {
            return Err(format!("expected item {want} but got {n}"));
        }
        let t = item
            .get("t")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("item {n} has no text t"))?;
        if t.trim().is_empty() {
            return Err(format!("item {n} is empty"));
        }
        out.push(t.trim().to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cues(n: usize, text: &str) -> Vec<Cue> {
        (0..n)
            .map(|i| Cue {
                start_ms: i as i64 * 1000,
                end_ms: i as i64 * 1000 + 900,
                text: text.into(),
            })
            .collect()
    }

    #[test]
    fn batches_by_count_and_size() {
        let b = make_batches(
            &cues(100, "hi"),
            Limits {
                max_cues: 40,
                max_chars: 100_000,
                first_cues: 10,
            },
        );
        assert_eq!(b, vec![0..10, 10..50, 50..90, 90..100]);
        let long = "x".repeat(1000);
        let b = make_batches(
            &cues(10, &long),
            Limits {
                max_cues: 40,
                max_chars: 2500,
                first_cues: 40,
            },
        );
        assert!(
            b.iter().all(|r| r.len() <= 2) && b.last().unwrap().end == 10,
            "{b:?}"
        );
        let covered: usize = b.iter().map(|r| r.len()).sum();
        assert_eq!(covered, 10);
        assert!(make_batches(&[], Limits::default()).is_empty());
    }

    #[test]
    fn prompt_numbers_are_global_and_keep_text() {
        let mut c = cues(3, "a");
        c[2].text = "two\nlines <i>x</i>".into();
        let u = user_prompt(&c, 1..3, None);
        let v: Value = serde_json::from_str(&u).unwrap();
        assert_eq!(v[0]["n"], 2);
        assert_eq!(v[1]["t"], "two\nlines <i>x</i>");
    }

    #[test]
    fn validates_answers() {
        let ok = parse_answer(
            "```json\n[{\"n\":4,\"t\":\"uno\"},{\"n\":5,\"t\":\"dos\"}]\n```",
            &[4, 5],
        )
        .unwrap();
        assert_eq!(ok, vec!["uno", "dos"]);
        assert!(parse_answer("[{\"n\":4,\"t\":\"uno\"}]", &[4, 5])
            .unwrap_err()
            .contains("expected 2"));
        assert!(
            parse_answer("[{\"n\":5,\"t\":\"x\"},{\"n\":4,\"t\":\"y\"}]", &[4, 5])
                .unwrap_err()
                .contains("expected item 4")
        );
        assert!(parse_answer("[{\"n\":4},{\"n\":5,\"t\":\"y\"}]", &[4, 5]).is_err());
        assert!(parse_answer("sorry, I can't", &[1]).is_err());
        assert_eq!(
            parse_answer("{\"cues\":[{\"n\":\"1\",\"t\":\"x\"}]}", &[1]).unwrap(),
            vec!["x"]
        );
        assert!(parse_answer("[{\"n\":1,\"t\":\"  \"}]", &[1]).is_err());
    }
}
