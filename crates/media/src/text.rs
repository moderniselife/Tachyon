//! Plain text from the descriptions books carry: EPUB and comic tags often hold a little HTML
//! (`<p class="description">SUMMARY:<br>...</p>`), which no app should show as it is.

/// The description as plain text: tags gone, line breaks and paragraphs kept, entities decoded.
/// `None` when nothing readable is left. (The rich version, with bold, lists and links, is
/// `crate::richtext`.)
pub fn plain_description(raw: &str) -> Option<String> {
    crate::richtext::describe_plain(raw).map(|s| s.trim().to_string())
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
