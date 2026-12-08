//! HDHomeRun-style tuners: `/discover.json` and `/lineup.json`.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Discover {
    pub tuner_count: Option<i32>,
    pub device_id: Option<String>,
    pub friendly_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineupEntry {
    pub guide_number: String,
    pub guide_name: String,
    pub url: String,
    pub hd: bool,
    pub logo: Option<String>,
    pub lineup_identifier: Option<String>,
}

pub fn parse_discover(json: &str) -> anyhow::Result<Discover> {
    let v: Value = serde_json::from_str(json)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(Discover { tuner_count: v.get("TunerCount").and_then(Value::as_i64).map(|n| n as i32).filter(|n| *n > 0), device_id: s("DeviceID"), friendly_name: s("FriendlyName") })
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.as_str(), "1" | "true" | "True"),
        _ => false,
    }
}

/// Entries without a stream URL are dropped; a relative URL is resolved against `base`.
pub fn parse_lineup(json: &str, base: &str) -> anyhow::Result<Vec<LineupEntry>> {
    let v: Value = serde_json::from_str(json)?;
    let arr = v.as_array().ok_or_else(|| anyhow::anyhow!("lineup.json is not a list"))?;
    let base = base.trim_end_matches('/');
    let mut out = vec![];
    for e in arr {
        let s = |k: &str| e.get(k).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))).filter(|s| !s.trim().is_empty());
        let Some(url) = s("URL") else { continue };
        let url = if url.starts_with("http://") || url.starts_with("https://") { url } else { format!("{base}/{}", url.trim_start_matches('/')) };
        let number = s("GuideNumber").unwrap_or_default();
        let name = s("GuideName").unwrap_or_else(|| number.clone());
        if number.is_empty() && name.is_empty() {
            continue;
        }
        out.push(LineupEntry {
            guide_number: number,
            guide_name: name,
            url,
            hd: truthy(e.get("HD")),
            logo: s("Logo").or_else(|| s("LogoURL")),
            lineup_identifier: s("lineupIdentifier").or_else(|| s("LineupIdentifier")),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_and_lineup() {
        let d = parse_discover(r#"{"FriendlyName":"10 Play","DeviceID":"ABCD1234","TunerCount":2,"BaseURL":"http://x"}"#).unwrap();
        assert_eq!(d, Discover { tuner_count: Some(2), device_id: Some("ABCD1234".into()), friendly_name: Some("10 Play".into()) });
        let l = parse_lineup(
            r#"[{"GuideNumber":"10","GuideName":"10 HD","URL":"http://h:5005/auto/v10","HD":1,"Logo":"http://l/10.png","lineupIdentifier":"10.au"},
                {"GuideNumber":"11","GuideName":"10 Bold","URL":"/auto/v11","HD":false},
                {"GuideNumber":"12","GuideName":"No url"},
                {"GuideNumber":13,"GuideName":"Numeric","URL":"http://h/13","HD":"1"}]"#,
            "http://h:5005/",
        )
        .unwrap();
        assert_eq!(l.len(), 3);
        assert!(l[0].hd && l[0].lineup_identifier.as_deref() == Some("10.au") && l[0].logo.is_some());
        assert_eq!(l[1].url, "http://h:5005/auto/v11");
        assert!(!l[1].hd);
        assert_eq!(l[2].guide_number, "13");
        assert!(l[2].hd);
        assert!(parse_lineup("{}", "http://h").is_err());
    }
}
