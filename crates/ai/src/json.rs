//! Models wrap JSON in prose and code fences; this finds the JSON value.

use serde_json::Value;

/// The first complete JSON object or array in `text` (code fences and chatter around it are ignored).
pub fn extract(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let bytes = t.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        if c != b'{' && c != b'[' {
            continue;
        }
        // scan to the matching close, honouring strings
        let (mut depth, mut in_str, mut esc) = (0i32, false, false);
        for (j, &d) in bytes.iter().enumerate().skip(i) {
            if in_str {
                if esc {
                    esc = false;
                } else if d == b'\\' {
                    esc = true;
                } else if d == b'"' {
                    in_str = false;
                }
                continue;
            }
            match d {
                b'"' => in_str = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Ok(v) = serde_json::from_str::<Value>(&t[i..=j]) {
                            return Some(v);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::extract;
    use serde_json::json;

    #[test]
    fn finds_json() {
        assert_eq!(extract("{\"a\": 1}"), Some(json!({"a": 1})));
        assert_eq!(
            extract("Sure!\n```json\n[{\"n\":1,\"t\":\"x ] y\"}]\n```\nDone."),
            Some(json!([{"n": 1, "t": "x ] y"}]))
        );
        assert_eq!(extract("no json here"), None);
        assert_eq!(extract("{broken"), None);
    }
}
