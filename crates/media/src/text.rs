//! Plain text from the descriptions books carry: EPUB and comic tags often hold a little HTML
//! (`<p class="description">SUMMARY:<br>...</p>`), which no app should show as it is.

/// The description as plain text: tags gone, line breaks and paragraphs kept, entities decoded.
/// `None` when nothing readable is left.
pub fn plain_description(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            // only treat it as a tag when it looks like one ("<p", "</p", "<br/", "<!--")
            let next = chars.peek().copied();
            if !matches!(next, Some(n) if n.is_ascii_alphabetic() || n == '/' || n == '!') {
                out.push(c);
                continue;
            }
            let mut tag = String::new();
            for t in chars.by_ref() {
                if t == '>' {
                    break;
                }
                tag.push(t);
            }
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            match name.as_str() {
                "br" => out.push('\n'),
                "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr"
                | "blockquote" => out.push_str("\n\n"),
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    let out = decode_entities(&out);
    // tidy: trim each line, at most one blank line in a row
    let mut lines: Vec<&str> = Vec::new();
    for l in out.lines() {
        let l = l.trim();
        if l.is_empty() && lines.last().is_none_or(|p| p.is_empty()) {
            continue;
        }
        lines.push(l);
    }
    let s = lines.join("\n").trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "rsquo" | "lsquo" => Some('\''),
            "ldquo" | "rdquo" => Some('"'),
            "hellip" => Some('…'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (decoded, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html() {
        let raw = "<p class=\"description\">SUMMARY:<br>No. 1 &amp; best &#8211; read.<br/><br/>It&#39;s good</p>";
        assert_eq!(
            plain_description(raw).unwrap(),
            "SUMMARY:\nNo. 1 & best – read.\n\nIt's good"
        );
    }

    #[test]
    fn plain_text_stays() {
        assert_eq!(plain_description("  a < b and c  ").unwrap(), "a < b and c");
        assert_eq!(plain_description("<p> </p>"), None);
    }

    #[test]
    fn paragraphs_become_blank_lines() {
        assert_eq!(
            plain_description("<p>One</p><p>Two</p>").unwrap(),
            "One\n\nTwo"
        );
    }
}
