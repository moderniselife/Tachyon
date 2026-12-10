use regex::Regex;
use std::sync::LazyLock;

/// `S.H.I.E.L.D.`-style dotted acronyms.
static RE_ACRONYM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Za-z](?:\.[A-Za-z])+\.?").expect("acronym regex"));

fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        _ => return None,
    })
}

/// Canonical form of a title for matching across sources.
///
/// Lower case, accents folded, a leading "the/a/an" dropped, `&` read as
/// "and", apostrophes and dots removed, other punctuation turned into a
/// space, runs of single letters (`S H I E L D`) joined, spaces collapsed.
pub fn normalize_title(title: &str) -> String {
    // Join dotted acronyms first ("S.H.I.E.L.D." -> "SHIELD").
    let joined = RE_ACRONYM.replace_all(title, |c: &regex::Captures| c[0].replace('.', ""));
    let mut out = String::with_capacity(joined.len());
    for ch in joined.chars() {
        match ch {
            '&' => out.push_str(" and "),
            '\'' | '\u{2019}' | '\u{2018}' | '`' => {}
            c if c.is_alphanumeric() => {
                for l in c.to_lowercase() {
                    match fold(l) {
                        Some(f) => out.push_str(f),
                        None => out.push(l),
                    }
                }
            }
            _ => out.push(' '),
        }
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut single_run = String::new();
    for tok in out.split_whitespace() {
        let mut chars = tok.chars();
        let is_single_letter =
            matches!((chars.next(), chars.next()), (Some(c), None) if c.is_alphabetic());
        if is_single_letter {
            single_run.push_str(tok);
        } else {
            if !single_run.is_empty() {
                tokens.push(std::mem::take(&mut single_run));
            }
            tokens.push(tok.to_string());
        }
    }
    if !single_run.is_empty() {
        tokens.push(single_run);
    }
    if tokens.len() > 1 && matches!(tokens[0].as_str(), "the" | "a" | "an") {
        tokens.remove(0);
    }
    tokens.join(" ")
}
