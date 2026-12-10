//! Locked fields: what an admin (or a `.nfo` file) has set by hand, which TMDB enrichment and
//! re-matching must never overwrite. The set is stored per title in `titles.locked_fields`.

use serde_json::{Map, Value};

/// Every field name that can be edited and locked.
pub const FIELDS: &[&str] = &[
    "title",
    "sortTitle",
    "originalTitle",
    "year",
    "overview",
    "tagline",
    "genres",
    "contentRating",
    "studios",
    "poster",
    "backdrop",
    "logo",
    "tmdbId",
    "imdbId",
    "tvdbId",
];

/// Whether `field` is a lockable field name.
pub fn is_field(field: &str) -> bool {
    FIELDS.contains(&field)
}

/// The `metadata` keys a field owns (enrichment writes them; a lock stops that).
pub fn metadata_keys(field: &str) -> &'static [&'static str] {
    match field {
        "title" => &["localizedTitle"],
        "originalTitle" => &["originalTitle"],
        "tagline" => &["tagline"],
        "genres" => &["genres"],
        "contentRating" => &["contentRating", "certifications"],
        "studios" => &["studios"],
        "poster" => &["poster", "thumb", "bg", "ink"],
        "backdrop" => &["backdrop"],
        "logo" => &["logo", "clearlogo"],
        "tmdbId" => &["tmdbId"],
        "imdbId" => &["imdbId"],
        "tvdbId" => &["tvdbId"],
        "year" => &["releaseDate"],
        _ => &[],
    }
}

/// Whether `field` is in the locked set.
pub fn is_locked(locked: &[String], field: &str) -> bool {
    locked.iter().any(|l| l == field)
}

/// Drop the keys of locked fields from an enrichment write (`put` or `fill` map).
pub fn strip_locked(map: &mut Map<String, Value>, locked: &[String]) {
    for field in locked {
        for key in metadata_keys(field) {
            map.remove(*key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn locked(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn strips_only_locked_keys() {
        let mut m =
            json!({"tagline": "x", "genres": ["a"], "poster": "/p", "bg": "#000", "rating": 7.0})
                .as_object()
                .unwrap()
                .clone();
        strip_locked(&mut m, &locked(&["tagline", "poster"]));
        assert!(!m.contains_key("tagline") && !m.contains_key("poster") && !m.contains_key("bg"));
        assert!(m.contains_key("genres") && m.contains_key("rating"));
    }

    #[test]
    fn nothing_locked_strips_nothing() {
        let mut m = json!({"tagline": "x"}).as_object().unwrap().clone();
        strip_locked(&mut m, &[]);
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn every_field_is_known() {
        assert!(is_field("overview") && is_field("poster") && !is_field("name"));
    }
}
