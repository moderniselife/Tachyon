//! Matching lineup channels to XMLTV channel ids.
//!
//! Rules, in order, per channel:
//! 1. the XMLTV id equals the lineup identifier / `tvg-id` (case-insensitive);
//! 2. the XMLTV id equals the guide number;
//! 3. a `<display-name>` equals the channel name (letters and digits only, case-insensitive,
//!    with and without a trailing "HD");
//! 4. a `<display-name>` equals the guide number, or "number name".

use std::collections::{HashMap, HashSet};

use crate::model::norm_name;
use crate::xmltv::XmltvChannel;

#[derive(Debug, Clone)]
pub struct LineupChannel {
    /// lineupIdentifier / tvg-id / number: the channel's stable key.
    pub key: String,
    pub number: String,
    pub name: String,
}

/// `ids` are all XMLTV channel ids seen (with or without `<channel>` elements); `defs` the channel
/// definitions. Returns, per lineup channel index, the XMLTV id to take the guide from.
pub fn match_channels(
    lineup: &[LineupChannel],
    defs: &[XmltvChannel],
    ids: &HashSet<String>,
) -> HashMap<usize, String> {
    let by_lower: HashMap<String, &String> =
        ids.iter().map(|i| (i.to_ascii_lowercase(), i)).collect();
    let mut by_name: HashMap<String, &str> = HashMap::new();
    for d in defs {
        if !ids.contains(&d.id) {
            continue;
        }
        for n in &d.names {
            let k = norm_name(n);
            if !k.is_empty() {
                by_name.entry(k).or_insert(&d.id);
            }
        }
    }
    let strip_hd = |k: &str| {
        k.strip_suffix("hd")
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let mut out = HashMap::new();
    for (i, c) in lineup.iter().enumerate() {
        let found = by_lower
            .get(&c.key.to_ascii_lowercase())
            .or_else(|| by_lower.get(&c.number.to_ascii_lowercase()))
            .map(|s| s.to_string())
            .or_else(|| {
                let n = norm_name(&c.name);
                by_name
                    .get(&n)
                    .or_else(|| strip_hd(&n).and_then(|s| by_name.get(&s)))
                    .or_else(|| by_name.get(&format!("{n}hd")))
                    .map(|s| s.to_string())
            })
            .or_else(|| {
                let num = norm_name(&c.number);
                by_name
                    .get(&num)
                    .or_else(|| by_name.get(&format!("{num}{}", norm_name(&c.name))))
                    .map(|s| s.to_string())
            });
        if let Some(f) = found {
            out.insert(i, f);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: &str, names: &[&str]) -> XmltvChannel {
        XmltvChannel {
            id: id.into(),
            names: names.iter().map(|s| s.to_string()).collect(),
            icon: None,
        }
    }
    fn lc(key: &str, number: &str, name: &str) -> LineupChannel {
        LineupChannel {
            key: key.into(),
            number: number.into(),
            name: name.into(),
        }
    }

    #[test]
    fn matching_rules() {
        let defs = vec![
            def("10.pe", &["10 Peach"]),
            def("7", &["7plus"]),
            def("x.gem", &["9Gem HD"]),
            def("tvg-9", &["Nine"]),
            def("55", &["Channel Fifty Five"]),
        ];
        let ids: HashSet<String> = ["10.pe", "7", "x.gem", "tvg-9", "55", "orphan.id"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let lineup = vec![
            lc("10.PE", "10", "Whatever"),   // 1: identifier, different case
            lc("seven", "7", "Seven"),       // 2: guide number
            lc("k1", "99", "9Gem"),          // 3: name matches "9Gem HD" without HD
            lc("k2", "98", "Nine HD"),       // 3: strip HD from the channel name
            lc("k3", "55.1", "Unrelated"),   // no match
            lc("k4", "orphan.id", "Orphan"), // id without a <channel>
            lc("k5", "10 Peach", "x"),       // 4: display name equals number
        ];
        let m = match_channels(&lineup, &defs, &ids);
        assert_eq!(m.get(&0).map(String::as_str), Some("10.pe"));
        assert_eq!(m.get(&1).map(String::as_str), Some("7"));
        assert_eq!(m.get(&2).map(String::as_str), Some("x.gem"));
        assert_eq!(m.get(&3).map(String::as_str), Some("tvg-9"));
        assert_eq!(m.get(&4), None);
        assert_eq!(m.get(&5).map(String::as_str), Some("orphan.id"));
        assert_eq!(m.get(&6).map(String::as_str), Some("10.pe"));
    }
}
