//! Safe rich text from the descriptions of books, films, shows and music.
//!
//! Descriptions arrive as plain text, Markdown, HTML (`<p class="description">SUMMARY:<br>...</p>`)
//! or a mix. Apps must never show the markup and must never run it, so the server turns the text
//! into a small structured model that the apps draw natively: paragraphs, headings, bullet and
//! numbered lists, quotes, line breaks, bold, italic and links. Nothing else survives.
//!
//! How the server is protected:
//! * The text is cut to [`MAX_INPUT`] bytes before anything reads it.
//! * Markdown is read by `pulldown-cmark`, an iterative parser (no recursion on nesting). Raw HTML
//!   it hands over, and HTML-only descriptions, go through the small tokenizer below: one pass, no
//!   regexes, no recursion, no backtracking.
//! * Only a fixed allow-list of tags does anything. `script`, `style`, `iframe`, `svg`, forms and
//!   the like lose their content too; unknown tags lose the tag but keep their text. Attributes
//!   are never kept, except a `href` that passes [`safe_link`] (http and https only).
//! * Open elements are tracked on a stack of at most [`MAX_DEPTH`]; blocks, spans and list items
//!   are counted and the output stops growing at a limit.
//! * Entities are decoded to at most the length of their source; numeric ones go through
//!   `char::from_u32`, so `&#0;` and surrogates become nothing.

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

/// Longest description read; the rest is ignored.
pub const MAX_INPUT: usize = 64 * 1024;
/// Open HTML elements tracked at once; deeper tags are ignored (their text is kept).
pub const MAX_DEPTH: usize = 32;
/// Blocks, and spans across all of them, kept in one description.
pub const MAX_BLOCKS: usize = 400;
pub const MAX_SPANS: usize = 4000;
/// Longest link kept.
pub const MAX_LINK: usize = 2048;

fn is_false(b: &bool) -> bool {
    !*b
}

/// A run of text with one style. A `"\n"` text is a line break.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// An `http` or `https` address, validated by [`safe_link`]; the text is what to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// One block of a description. Nested lists are flattened into one list; a quote is a block of
/// its own per paragraph (apps draw neighbours together).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    Paragraph {
        spans: Vec<Span>,
    },
    /// `level` 1 (biggest) to 6.
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Quote {
        spans: Vec<Span>,
    },
    List {
        ordered: bool,
        /// Number of the first item of a numbered list.
        start: u32,
        items: Vec<Vec<Span>>,
    },
}

/// What the API sends for a description: the plain text old apps show, and the rich blocks when
/// there is anything to draw beyond plain paragraphs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Described {
    pub plain: Option<String>,
    pub rich: Option<Vec<Block>>,
}

/// Plain text, plus rich blocks when the text has formatting or links. Text without any markup is
/// returned untouched (and without blocks), so existing plain descriptions look as before.
pub fn describe(raw: &str) -> Described {
    if !may_have_markup(raw) {
        let t = raw.trim();
        return Described {
            plain: (!t.is_empty()).then(|| raw.to_string()),
            rich: None,
        };
    }
    let blocks = parse(raw);
    let features = blocks.iter().any(Block::has_features);
    if !features && !has_html_like(raw) {
        let t = raw.trim();
        return Described {
            plain: (!t.is_empty()).then(|| raw.to_string()),
            rich: None,
        };
    }
    let plain = plain(&blocks);
    Described {
        plain: (!plain.is_empty()).then_some(plain),
        rich: features.then_some(blocks),
    }
}

/// Just the plain rendering (what [`describe`] puts in `plain`).
pub fn describe_plain(raw: &str) -> Option<String> {
    describe(raw).plain
}

impl Block {
    fn spans(&self) -> Vec<&Span> {
        match self {
            Block::Paragraph { spans } | Block::Heading { spans, .. } | Block::Quote { spans } => {
                spans.iter().collect()
            }
            Block::List { items, .. } => items.iter().flatten().collect(),
        }
    }

    /// Anything beyond plain paragraphs and line breaks.
    fn has_features(&self) -> bool {
        match self {
            Block::Paragraph { spans } => {
                spans.iter().any(|s| s.bold || s.italic || s.href.is_some())
            }
            _ => true,
        }
    }
}

/// Cheap check that skips the parser for ordinary plain text.
fn may_have_markup(raw: &str) -> bool {
    let b = raw.as_bytes();
    if b.iter()
        .any(|c| matches!(c, b'<' | b'&' | b'*' | b'_' | b'[' | b'`' | b'#' | b'~'))
    {
        return true;
    }
    if raw.contains("http://") || raw.contains("https://") {
        return true;
    }
    raw.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("- ")
            || l.starts_with("+ ")
            || l.starts_with("> ")
            || l.split_once(". ").is_some_and(|(n, _)| {
                !n.is_empty() && n.len() < 4 && n.bytes().all(|c| c.is_ascii_digit())
            })
    })
}

/// `<tag`, `</`, `<!` or an entity: text that needs more than reading as it is.
fn has_html_like(raw: &str) -> bool {
    let b = raw.as_bytes();
    for (i, c) in b.iter().enumerate() {
        match c {
            b'<' => {
                if matches!(b.get(i + 1), Some(n) if n.is_ascii_alphabetic() || *n == b'/' || *n == b'!')
                {
                    return true;
                }
            }
            b'&' => {
                if let Some(n) = b.get(i + 1) {
                    if n.is_ascii_alphanumeric() || *n == b'#' {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// Parse a description (plain, Markdown, HTML or a mix) into safe blocks.
pub fn parse(raw: &str) -> Vec<Block> {
    let mut n = raw.len().min(MAX_INPUT);
    while !raw.is_char_boundary(n) {
        n -= 1;
    }
    let raw = &raw[..n];
    let mut b = Builder::default();
    let mut html = String::new();
    let mut in_html_block = false;
    for ev in Parser::new(raw) {
        if b.full() {
            break;
        }
        match ev {
            Event::Start(Tag::HtmlBlock) => {
                in_html_block = true;
                html.clear();
            }
            Event::End(TagEnd::HtmlBlock) => {
                in_html_block = false;
                let h = std::mem::take(&mut html);
                b.html(&h);
            }
            Event::Html(s) if in_html_block => html.push_str(&s),
            Event::Html(s) | Event::InlineHtml(s) => b.html(&s),
            Event::Text(s) => b.text(&s, false),
            Event::Code(s) => b.text(&s, false),
            Event::SoftBreak | Event::HardBreak => b.line_break(),
            Event::Rule => b.flush(),
            Event::Start(t) => match t {
                Tag::Paragraph | Tag::CodeBlock(_) => b.flush(),
                Tag::Heading { level, .. } => {
                    b.flush();
                    b.heading = Some(level as u8);
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote_depth += 1;
                }
                Tag::List(first) => b.begin_list(first.is_some(), first.unwrap_or(1) as u32),
                Tag::Item => b.begin_item(),
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Link { dest_url, .. } => {
                    b.set_link(&dest_url);
                }
                Tag::Image { .. } => b.images += 1,
                _ => {}
            },
            Event::End(t) => match t {
                TagEnd::Paragraph | TagEnd::CodeBlock => b.flush(),
                TagEnd::Heading(_) => {
                    b.flush();
                    b.heading = None;
                }
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote_depth = b.quote_depth.saturating_sub(1);
                }
                TagEnd::List(_) => b.end_list(),
                TagEnd::Item => b.end_item(),
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Link => b.link = None,
                TagEnd::Image => b.images = b.images.saturating_sub(1),
                _ => {}
            },
            _ => {}
        }
    }
    b.finish()
}

/// What an open HTML element did, so closing it can undo exactly that.
#[derive(Clone, Copy, PartialEq)]
enum Eff {
    Bold,
    Italic,
    /// Whether this `<a>` set the link (a bad address, or a link inside a link, does not).
    Link(bool),
    Block,
    Heading,
    Quote,
    List,
    Item,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    cur: Vec<Span>,
    spans_total: usize,
    bold: u32,
    italic: u32,
    link: Option<String>,
    heading: Option<u8>,
    quote_depth: u32,
    images: u32,
    list_depth: u32,
    list: Option<ListState>,
    item: Option<Vec<Span>>,
    stack: Vec<(&'static str, Eff)>,
    /// Inside a tag whose content is dropped: its name and how many of it are open.
    skip: Option<(&'static str, u32)>,
}

struct ListState {
    ordered: bool,
    start: u32,
    items: Vec<Vec<Span>>,
}

impl Builder {
    fn full(&self) -> bool {
        self.blocks.len() >= MAX_BLOCKS || self.spans_total >= MAX_SPANS
    }

    fn skipping(&self) -> bool {
        self.skip.is_some() || self.images > 0
    }

    fn style_matches(s: &Span, bold: bool, italic: bool, href: &Option<String>) -> bool {
        s.bold == bold && s.italic == italic && &s.href == href
    }

    /// Add text in the current style. `collapse` squeezes whitespace the way HTML does.
    fn text(&mut self, s: &str, collapse: bool) {
        if self.skipping() || self.full() {
            return;
        }
        let mut clean = String::with_capacity(s.len());
        let mut prev_space = self
            .cur
            .last()
            .is_some_and(|l| l.text.ends_with([' ', '\n']));
        for c in s.chars() {
            if is_bad_char(c) {
                continue;
            }
            if collapse && c.is_whitespace() {
                if !prev_space {
                    clean.push(' ');
                }
                prev_space = true;
                continue;
            }
            prev_space = c == ' ' || c == '\n';
            clean.push(if c == '\r' { '\n' } else { c });
        }
        if clean.is_empty() {
            return;
        }
        if self.link.is_some() {
            self.push_span(clean, self.link.clone());
            return;
        }
        // bare web addresses become links
        let mut rest = clean.as_str();
        while let Some(i) = rest.find("http") {
            let tail = &rest[i..];
            let ok_prefix = tail.starts_with("http://") || tail.starts_with("https://");
            let before_ok = rest[..i]
                .chars()
                .next_back()
                .is_none_or(|p| !p.is_alphanumeric());
            if !(ok_prefix && before_ok) {
                self.push_span(rest[..i + 4].to_string(), None);
                rest = &rest[i + 4..];
                continue;
            }
            let end = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
                .unwrap_or(tail.len());
            let url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
            match safe_link(url) {
                Some(u) => {
                    if i > 0 {
                        self.push_span(rest[..i].to_string(), None);
                    }
                    self.push_span(u.clone(), Some(u));
                    rest = &rest[i + url.len()..];
                }
                None => {
                    self.push_span(rest[..i + 4].to_string(), None);
                    rest = &rest[i + 4..];
                }
            }
        }
        if !rest.is_empty() {
            self.push_span(rest.to_string(), None);
        }
    }

    fn push_span(&mut self, text: String, href: Option<String>) {
        if text.is_empty() || self.spans_total >= MAX_SPANS {
            return;
        }
        let (bold, italic) = (self.bold > 0, self.italic > 0);
        if let Some(l) = self.cur.last_mut() {
            if Self::style_matches(l, bold, italic, &href) && !l.text.ends_with('\n') {
                l.text.push_str(&text);
                return;
            }
        }
        self.spans_total += 1;
        self.cur.push(Span {
            text,
            bold,
            italic,
            href,
        });
    }

    fn line_break(&mut self) {
        if self.skipping() || self.full() {
            return;
        }
        let (bold, italic, href) = (self.bold > 0, self.italic > 0, self.link.clone());
        if let Some(l) = self.cur.last_mut() {
            if Self::style_matches(l, bold, italic, &href) {
                l.text.push('\n');
                return;
            }
        }
        self.spans_total += 1;
        self.cur.push(Span {
            text: "\n".into(),
            bold,
            italic,
            href,
        });
    }

    fn set_link(&mut self, url: &str) -> bool {
        if self.link.is_none() {
            if let Some(u) = safe_link(url) {
                self.link = Some(u);
                return true;
            }
        }
        false
    }

    /// End the current paragraph, heading or quote line.
    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.cur);
        trim_spans(&mut spans);
        if spans.is_empty() {
            return;
        }
        if self.list_depth > 0 {
            if let Some(item) = self.item.as_mut() {
                if !item.is_empty() {
                    item.push(Span {
                        text: "\n".into(),
                        ..Span::default()
                    });
                }
                item.extend(spans);
                return;
            }
        }
        if self.blocks.len() >= MAX_BLOCKS {
            return;
        }
        let block = if self.quote_depth > 0 {
            Block::Quote { spans }
        } else if let Some(level) = self.heading {
            Block::Heading { level, spans }
        } else {
            Block::Paragraph { spans }
        };
        self.blocks.push(block);
    }

    fn begin_list(&mut self, ordered: bool, start: u32) {
        self.flush();
        self.list_depth += 1;
        if self.list_depth == 1 {
            self.list = Some(ListState {
                ordered,
                start,
                items: Vec::new(),
            });
        } else {
            // nested lists join the outer one
            self.end_item_keep_list();
        }
    }

    fn begin_item(&mut self) {
        if self.list_depth == 0 {
            self.flush();
            return;
        }
        self.end_item_keep_list();
        self.item = Some(Vec::new());
    }

    fn end_item_keep_list(&mut self) {
        self.flush();
        if let Some(item) = self.item.take() {
            if !item.is_empty() {
                if let Some(l) = self.list.as_mut() {
                    if l.items.len() < MAX_SPANS {
                        l.items.push(item);
                    }
                }
            }
        }
    }

    fn end_item(&mut self) {
        self.end_item_keep_list();
    }

    fn end_list(&mut self) {
        if self.list_depth == 0 {
            return;
        }
        self.end_item_keep_list();
        self.list_depth -= 1;
        if self.list_depth == 0 {
            if let Some(l) = self.list.take() {
                if !l.items.is_empty() && self.blocks.len() < MAX_BLOCKS {
                    self.blocks.push(Block::List {
                        ordered: l.ordered,
                        start: l.start,
                        items: l.items,
                    });
                }
            }
        }
    }

    // ---- HTML ----

    fn html(&mut self, s: &str) {
        let mut t = Tokenizer { s, i: 0 };
        // a script or style still open from an earlier piece: carry on skipping
        if let Some((name, _)) = self.skip {
            if is_raw(name) && !t.skip_raw(name) {
                return;
            }
            if is_raw(name) {
                self.skip = None;
            }
        }
        while let Some(tok) = t.next() {
            if self.full() {
                return;
            }
            match tok {
                Tok::Text(x) => self.text(&x, true),
                Tok::Open { name, href, .. } if name == "br" => {
                    let _ = href;
                    self.line_break();
                }
                Tok::Open {
                    name,
                    href,
                    selfclose,
                } => {
                    self.open(&name, href, selfclose);
                    if let Some((n, _)) = self.skip {
                        if is_raw(n) && !selfclose {
                            if t.skip_raw(n) {
                                self.skip = None;
                            } else {
                                return;
                            }
                        }
                    }
                }
                Tok::Close { name } => self.close(&name),
            }
        }
    }

    fn open(&mut self, name: &str, href: Option<String>, selfclose: bool) {
        if let Some((n, depth)) = self.skip {
            if n == name && !selfclose {
                self.skip = Some((n, depth + 1));
            }
            return;
        }
        if let Some(n) = skip_name(name) {
            if !selfclose {
                self.skip = Some((n, 1));
            }
            return;
        }
        if name == "hr" {
            self.flush();
            return;
        }
        let Some((tag, eff)) = classify(name) else {
            return;
        };
        if self.stack.len() >= MAX_DEPTH {
            return;
        }
        let eff = match eff {
            Eff::Link(_) => {
                let set = match href {
                    Some(h) => self.set_link(&h),
                    None => false,
                };
                Eff::Link(set)
            }
            e => e,
        };
        match eff {
            Eff::Bold => self.bold += 1,
            Eff::Italic => self.italic += 1,
            Eff::Block => self.flush(),
            Eff::Heading => {
                self.flush();
                self.heading = Some(heading_level(name));
            }
            Eff::Quote => {
                self.flush();
                self.quote_depth += 1;
            }
            Eff::List => self.begin_list(name == "ol", 1),
            Eff::Item => self.begin_item(),
            Eff::Link(_) => {}
        }
        if selfclose {
            // `<b/>` and friends: nothing to wrap
            self.undo(eff);
        } else {
            self.stack.push((tag, eff));
        }
    }

    fn close(&mut self, name: &str) {
        if let Some((n, depth)) = self.skip {
            if n == name {
                if depth <= 1 {
                    self.skip = None;
                } else {
                    self.skip = Some((n, depth - 1));
                }
            }
            return;
        }
        let Some((tag, _)) = classify(name) else {
            return;
        };
        let Some(pos) = self.stack.iter().rposition(|(t, _)| *t == tag) else {
            if matches!(name, "p" | "div") {
                self.flush();
            }
            return;
        };
        while self.stack.len() > pos {
            if let Some((_, eff)) = self.stack.pop() {
                self.undo(eff);
            }
        }
    }

    fn undo(&mut self, eff: Eff) {
        match eff {
            Eff::Bold => self.bold = self.bold.saturating_sub(1),
            Eff::Italic => self.italic = self.italic.saturating_sub(1),
            Eff::Link(set) => {
                if set {
                    self.link = None;
                }
            }
            Eff::Block => self.flush(),
            Eff::Heading => {
                self.flush();
                self.heading = None;
            }
            Eff::Quote => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            Eff::List => self.end_list(),
            Eff::Item => self.end_item(),
        }
    }

    fn finish(mut self) -> Vec<Block> {
        while let Some((_, eff)) = self.stack.pop() {
            self.undo(eff);
        }
        self.flush();
        while self.list_depth > 0 {
            self.end_list();
        }
        self.blocks
    }
}

fn heading_level(name: &str) -> u8 {
    name.as_bytes()
        .get(1)
        .filter(|c| (b'1'..=b'6').contains(c))
        .map_or(3, |c| c - b'0')
}

/// Tags that do something, with what.
fn classify(name: &str) -> Option<(&'static str, Eff)> {
    Some(match name {
        "b" => ("b", Eff::Bold),
        "strong" => ("strong", Eff::Bold),
        "i" => ("i", Eff::Italic),
        "em" => ("em", Eff::Italic),
        "cite" => ("cite", Eff::Italic),
        "a" => ("a", Eff::Link(false)),
        "p" => ("p", Eff::Block),
        "div" => ("div", Eff::Block),
        "section" => ("section", Eff::Block),
        "article" => ("article", Eff::Block),
        "header" => ("header", Eff::Block),
        "footer" => ("footer", Eff::Block),
        "tr" => ("tr", Eff::Block),
        "table" => ("table", Eff::Block),
        "dt" => ("dt", Eff::Block),
        "dd" => ("dd", Eff::Block),
        "pre" => ("pre", Eff::Block),
        "h1" => ("h1", Eff::Heading),
        "h2" => ("h2", Eff::Heading),
        "h3" => ("h3", Eff::Heading),
        "h4" => ("h4", Eff::Heading),
        "h5" => ("h5", Eff::Heading),
        "h6" => ("h6", Eff::Heading),
        "blockquote" => ("blockquote", Eff::Quote),
        "ul" => ("ul", Eff::List),
        "ol" => ("ol", Eff::List),
        "li" => ("li", Eff::Item),
        _ => return None,
    })
}

/// Tags whose content is dropped, not just the tag.
fn skip_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "script" => "script",
        "style" => "style",
        "iframe" => "iframe",
        "object" => "object",
        "embed" => "embed",
        "template" => "template",
        "svg" => "svg",
        "math" => "math",
        "head" => "head",
        "title" => "title",
        "noscript" => "noscript",
        "textarea" => "textarea",
        "select" => "select",
        "applet" => "applet",
        "canvas" => "canvas",
        "audio" => "audio",
        "video" => "video",
        "frameset" => "frameset",
        _ => return None,
    })
}

/// Tags whose content is raw text up to the closing tag, so a `<` inside is not a tag.
fn is_raw(name: &str) -> bool {
    matches!(
        name,
        "script" | "style" | "textarea" | "title" | "noscript" | "iframe"
    )
}

fn is_bad_char(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t' && c != '\r')
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{FFFD}')
}

fn trim_spans(spans: &mut Vec<Span>) {
    while spans.last().is_some_and(|s| s.text.trim().is_empty()) {
        spans.pop();
    }
    if let Some(l) = spans.last_mut() {
        let t = l.text.trim_end().len();
        l.text.truncate(t);
    }
    let lead = spans
        .iter()
        .take_while(|s| s.text.trim().is_empty())
        .count();
    spans.drain(..lead);
    if let Some(f) = spans.first_mut() {
        let t = f.text.trim_start().to_string();
        f.text = t;
    }
}

/// The address if it is safe to open: `http` or `https`, a host, no spaces or control
/// characters, no markup characters, at most [`MAX_LINK`] long. Everything else (`javascript:`,
/// `data:`, `file:`, `vbscript:`, relative, `mailto:` ...) is refused.
pub fn safe_link(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() || u.len() > MAX_LINK {
        return None;
    }
    if u.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\\' | '`'))
    {
        return None;
    }
    let lower_start: String = u.chars().take(8).collect::<String>().to_ascii_lowercase();
    let after = if lower_start.starts_with("https://") {
        &u[8..]
    } else if lower_start.starts_with("http://") {
        &u[7..]
    } else {
        return None;
    };
    // a host must follow, and no credentials in front of it
    let host_end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let host = &after[..host_end];
    if host.is_empty()
        || host.contains('@')
        || !host.starts_with(|c: char| c.is_alphanumeric() || c == '[')
    {
        return None;
    }
    Some(u.to_string())
}

/// The plain-text rendering of blocks: paragraphs separated by a blank line, `• ` and `1. ` for
/// lists, links as `text (address)` when the text isn't the address.
pub fn plain(blocks: &[Block]) -> String {
    fn spans_text(spans: &[Span], out: &mut String) {
        for s in spans {
            out.push_str(&s.text);
            if let Some(h) = &s.href {
                if s.text.trim() != h {
                    out.push_str(" (");
                    out.push_str(h);
                    out.push(')');
                }
            }
        }
    }
    let mut out = String::new();
    for b in blocks {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        match b {
            Block::Paragraph { spans } | Block::Heading { spans, .. } | Block::Quote { spans } => {
                spans_text(spans, &mut out)
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    if *ordered {
                        out.push_str(&format!("{}. ", *start as usize + i));
                    } else {
                        out.push_str("• ");
                    }
                    spans_text(it, &mut out);
                }
            }
        }
    }
    out
}

/// Every span of every block, for callers that only need to look at them.
pub fn all_spans(blocks: &[Block]) -> Vec<&Span> {
    blocks.iter().flat_map(Block::spans).collect()
}

// ---- the HTML tokenizer: one pass over the text, no recursion ----

enum Tok {
    Text(String),
    Open {
        name: String,
        href: Option<String>,
        selfclose: bool,
    },
    Close {
        name: String,
    },
}

struct Tokenizer<'a> {
    s: &'a str,
    i: usize,
}

impl Tokenizer<'_> {
    /// Move past `</name` ... `>` (case-insensitive). False when the text ends first.
    fn skip_raw(&mut self, name: &str) -> bool {
        let b = self.s.as_bytes();
        let n = name.as_bytes();
        let mut i = self.i;
        while let Some(off) = memchr(b'<', &b[i..]) {
            let p = i + off;
            if b.get(p + 1) == Some(&b'/')
                && b.len() >= p + 2 + n.len()
                && b[p + 2..p + 2 + n.len()].eq_ignore_ascii_case(n)
            {
                let after = p + 2 + n.len();
                if b.get(after).is_none_or(|c| !c.is_ascii_alphanumeric()) {
                    self.i = match memchr(b'>', &b[after..]) {
                        Some(g) => after + g + 1,
                        None => b.len(),
                    };
                    return true;
                }
            }
            i = p + 1;
        }
        self.i = b.len();
        false
    }

    fn next(&mut self) -> Option<Tok> {
        let b = self.s.as_bytes();
        loop {
            if self.i >= b.len() {
                return None;
            }
            if b[self.i] != b'<' {
                let end = memchr(b'<', &b[self.i..]).map_or(b.len(), |o| self.i + o);
                let text = decode_entities(&self.s[self.i..end]);
                self.i = end;
                return Some(Tok::Text(text));
            }
            let next = b.get(self.i + 1).copied();
            match next {
                Some(c) if c.is_ascii_alphabetic() => {
                    if let Some(t) = self.open_tag() {
                        return Some(t);
                    }
                }
                Some(b'/') if b.get(self.i + 2).is_some_and(u8::is_ascii_alphabetic) => {
                    let start = self.i + 2;
                    let mut e = start;
                    while e < b.len() && e - start < 16 && b[e].is_ascii_alphanumeric() {
                        e += 1;
                    }
                    let name = self.s[start..e].to_ascii_lowercase();
                    self.i = match memchr(b'>', &b[e..]) {
                        Some(g) => e + g + 1,
                        None => b.len(),
                    };
                    return Some(Tok::Close { name });
                }
                Some(b'!') => {
                    if self.s[self.i..].starts_with("<!--") {
                        self.i = match self.s[self.i + 4..].find("-->") {
                            Some(g) => self.i + 4 + g + 3,
                            None => b.len(),
                        };
                    } else {
                        self.i = match memchr(b'>', &b[self.i..]) {
                            Some(g) => self.i + g + 1,
                            None => b.len(),
                        };
                    }
                }
                Some(b'?') => {
                    self.i = match memchr(b'>', &b[self.i..]) {
                        Some(g) => self.i + g + 1,
                        None => b.len(),
                    };
                }
                _ => {
                    // a lone `<` is text
                    let end = memchr(b'<', &b[self.i + 1..]).map_or(b.len(), |o| self.i + 1 + o);
                    let text = decode_entities(&self.s[self.i..end]);
                    self.i = end;
                    return Some(Tok::Text(text));
                }
            }
        }
    }

    /// `<name attr="v" ...>`; only `href` is kept. Text ends the tag early if it never closes.
    fn open_tag(&mut self) -> Option<Tok> {
        let b = self.s.as_bytes();
        let start = self.i + 1;
        let mut e = start;
        while e < b.len() && b[e].is_ascii_alphanumeric() {
            e += 1;
        }
        if e - start > 16 {
            // not a tag we know; skip to its end
            self.i = match memchr(b'>', &b[e..]) {
                Some(g) => e + g + 1,
                None => b.len(),
            };
            return None;
        }
        let name = self.s[start..e].to_ascii_lowercase();
        let mut i = e;
        let mut href = None;
        let mut selfclose = false;
        let mut attrs = 0;
        loop {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
                selfclose = b[i] == b'/';
                i += 1;
            }
            if i >= b.len() {
                self.i = b.len();
                return None;
            }
            if b[i] == b'>' {
                i += 1;
                break;
            }
            // attribute name
            let ns = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/')
            {
                i += 1;
            }
            if i == ns {
                i += 1; // stray `=` or similar
                continue;
            }
            selfclose = false;
            let aname = self.s[ns..i].to_ascii_lowercase();
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut val: Option<&str> = None;
            if b.get(i) == Some(&b'=') {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                match b.get(i) {
                    Some(&q) if q == b'"' || q == b'\'' => {
                        let vs = i + 1;
                        match memchr(q, &b[vs..]) {
                            Some(g) => {
                                val = Some(&self.s[vs..vs + g]);
                                i = vs + g + 1;
                            }
                            None => {
                                self.i = b.len();
                                return None;
                            }
                        }
                    }
                    Some(_) => {
                        let vs = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        val = Some(&self.s[vs..i]);
                    }
                    None => {}
                }
            }
            attrs += 1;
            if aname == "href" && href.is_none() && attrs <= 64 {
                if let Some(v) = val {
                    if v.len() <= MAX_LINK * 2 {
                        href = Some(decode_entities(v));
                    }
                }
            }
        }
        self.i = i;
        Some(Tok::Open {
            name,
            href,
            selfclose,
        })
    }
}

fn memchr(needle: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|b| *b == needle)
}

/// Decode `&amp;`-style and numeric entities; unknown ones stay as written. Never longer than
/// the input.
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..]
            .bytes()
            .take(12)
            .position(|c| c == b';')
            .map(|p| p + 1);
        let decoded = end.and_then(|e| entity(&rest[1..e]));
        match (decoded, end) {
            (Some(c), Some(e)) => {
                if let Some(c) = c {
                    out.push(c);
                }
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

/// `Some(Some(c))` a character, `Some(None)` a known entity that shows nothing, `None` unknown.
fn entity(name: &str) -> Option<Option<char>> {
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "rsquo" | "lsquo" | "sbquo" => '\'',
        "ldquo" | "rdquo" | "bdquo" => '"',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "bull" | "middot" => '•',
        "laquo" => '«',
        "raquo" => '»',
        "eacute" => 'é',
        "egrave" => 'è',
        "agrave" => 'à',
        "aacute" => 'á',
        "uuml" => 'ü',
        "ouml" => 'ö',
        "auml" => 'ä',
        "ntilde" => 'ñ',
        "ccedil" => 'ç',
        "szlig" => 'ß',
        n if n.starts_with("#x") || n.starts_with("#X") => {
            return Some(u32::from_str_radix(&n[2..], 16).ok().and_then(numeric))
        }
        n if n.starts_with('#') => return Some(n[1..].parse::<u32>().ok().and_then(numeric)),
        _ => return None,
    };
    Some(Some(c))
}

fn numeric(n: u32) -> Option<char> {
    char::from_u32(n).filter(|c| !is_bad_char(*c) && *c != '\0')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn p(text: &str) -> String {
        plain(&parse(text))
    }

    fn all_text(blocks: &[Block]) -> String {
        all_spans(blocks).iter().map(|s| s.text.as_str()).collect()
    }

    fn links(blocks: &[Block]) -> Vec<String> {
        all_spans(blocks)
            .iter()
            .filter_map(|s| s.href.clone())
            .collect()
    }

    #[test]
    fn benign_html() {
        let raw = "<p class=\"description\">SUMMARY:<br>No. 1 &amp; <b>best</b> &#8211; read.<br/><br/>It&#39;s <i>good</i></p>";
        let d = describe(raw);
        assert_eq!(
            d.plain.unwrap(),
            "SUMMARY:\nNo. 1 & best – read.\n\nIt's good"
        );
        let rich = d.rich.unwrap();
        let sp = all_spans(&rich);
        assert!(sp.iter().any(|s| s.bold && s.text == "best"));
        assert!(sp.iter().any(|s| s.italic && s.text == "good"));
    }

    #[test]
    fn plain_text_is_untouched() {
        let d = describe("  A man walks.\n\nThen a dog.  ");
        assert_eq!(d.plain.as_deref(), Some("  A man walks.\n\nThen a dog.  "));
        assert!(d.rich.is_none());
        assert_eq!(describe("   ").plain, None);
        // markup characters in ordinary prose change nothing
        let d = describe("AT&T and Q&A, snake_case, 5 * 3");
        assert_eq!(d.plain.as_deref(), Some("AT&T and Q&A, snake_case, 5 * 3"));
        assert!(d.rich.is_none());
        assert_eq!(describe_plain("a < b and c").unwrap(), "a < b and c");
        assert_eq!(describe_plain("<p> </p>"), None);
    }

    #[test]
    fn paragraphs_become_blank_lines() {
        assert_eq!(p("<p>One</p><p>Two</p>"), "One\n\nTwo");
        assert_eq!(p("<div>One</div>Two"), "One\n\nTwo");
    }

    #[test]
    fn markdown() {
        let raw = "# Title\n\nSome **bold** and *italic* with a [link](https://example.com/a?b=1).\n\n- one\n- two\n  - nested\n\n1. first\n2. second\n\n> quoted words\n\n---\n\nEnd";
        let b = parse(raw);
        assert!(matches!(&b[0], Block::Heading { level: 1, .. }));
        assert!(
            matches!(&b[2], Block::List { ordered: false, items, .. } if items.len() == 3),
            "{b:?}"
        );
        assert!(
            matches!(&b[3], Block::List { ordered: true, start: 1, items, .. } if items.len() == 2)
        );
        assert!(matches!(&b[4], Block::Quote { .. }));
        assert_eq!(links(&b), vec!["https://example.com/a?b=1"]);
        let sp = all_spans(&b);
        assert!(sp.iter().any(|s| s.bold && s.text == "bold"));
        assert!(sp.iter().any(|s| s.italic && s.text == "italic"));
        assert!(plain(&b).contains("• one\n• two\n• nested"));
        assert!(plain(&b).contains("1. first\n2. second"));
    }

    #[test]
    fn mixed_markdown_and_html() {
        let raw = "Intro with <b>html bold</b> and **md bold**.\n\n<p>A <a href=\"https://example.org\">site</a><br>next line</p>\n\nAfter";
        let b = parse(raw);
        let t = plain(&b);
        assert!(t.contains("html bold and md bold."), "{t}");
        assert!(t.contains("site (https://example.org)\nnext line"), "{t}");
        assert!(t.ends_with("After"));
        assert_eq!(links(&b), vec!["https://example.org"]);
        assert!(!t.contains('<') && !t.contains("**"));
    }

    #[test]
    fn hostile_html_is_dropped() {
        let raw = "<p onclick=\"alert(1)\">Hi<script>alert('x'); if (a<b) {}</script> there</p>\
<style>p{color:red}</style><iframe src=\"http://evil\">frame text</iframe><img src=x onerror=alert(1)>\
<svg><circle/><text>svg text</text></svg><!-- hidden --><form action=\"/x\"><input value=\"v\">Form text</form>\
<object data=\"x\">obj</object><a href=\"javascript:alert(1)\">click</a><foo>kept</foo>";
        let b = parse(raw);
        let t = all_text(&b);
        for bad in [
            "alert",
            "color",
            "frame text",
            "svg text",
            "hidden",
            "obj",
            "onerror",
            "onclick",
        ] {
            assert!(!t.contains(bad), "{bad} in {t}");
        }
        assert!(t.contains("Hi"), "{t}");
        assert!(t.contains("there"));
        assert!(t.contains("click"));
        assert!(t.contains("kept"));
        assert!(t.contains("Form text"));
        assert!(links(&b).is_empty());
    }

    #[test]
    fn markdown_bad_links() {
        for url in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html;base64,AAAA",
            "vbscript:x",
            "file:///etc/passwd",
            "/relative/path",
            "//evil.example/x",
            "mailto:a@b.c",
        ] {
            let b = parse(&format!("see [the page]({url}) now"));
            assert!(links(&b).is_empty(), "{url}");
            assert_eq!(all_text(&b), "see the page now", "{url}");
        }
        let b = parse("<javascript:alert(1)> and <https://ok.example/x>");
        assert_eq!(links(&b), vec!["https://ok.example/x"]);
    }

    #[test]
    fn link_table() {
        let ok = [
            "http://example.com",
            "https://example.com/a/b?c=d#e",
            "HTTPS://EXAMPLE.COM",
            "https://[::1]:8080/x",
            "https://example.com/a%20b",
        ];
        let bad = [
            "",
            "example.com",
            "ftp://example.com",
            "javascript:alert(1)",
            "java\tscript:alert(1)",
            "https://",
            "https:///x",
            "https://user:pw@example.com",
            "https://exa mple.com",
            "https://example.com/\"onmouseover=x",
            "https://example.com/<b>",
            "  javascript:alert(1)",
            "https:\\\\example.com",
            "data:text/plain,hi",
            "\u{0}https://example.com",
        ];
        for u in ok {
            assert!(safe_link(u).is_some(), "{u}");
        }
        for u in bad {
            assert!(safe_link(u).is_none(), "{u:?}");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_LINK));
        assert!(safe_link(&long).is_none());
    }

    #[test]
    fn html_links_and_bare_urls() {
        let b = parse("<a href=\"https://a.example/?x=1&amp;y=2\">one</a> <a href='javascript:x'>two</a> see https://b.example/path. Done");
        assert_eq!(
            links(&b),
            vec!["https://a.example/?x=1&y=2", "https://b.example/path"]
        );
        let b = parse("Visit https://b.example/path, then (http://c.example).");
        assert_eq!(
            links(&b),
            vec!["https://b.example/path", "http://c.example"]
        );
        let d = describe("Plain text with https://x.example/y in it");
        assert!(d.rich.is_some());
    }

    #[test]
    fn lists_in_html() {
        let b = parse("<ul><li>a<li>b <b>bold</b></ul><ol><li>x</li><li>y</li></ol>");
        assert!(matches!(&b[0], Block::List { ordered: false, items, .. } if items.len() == 2));
        assert!(matches!(&b[1], Block::List { ordered: true, items, .. } if items.len() == 2));
    }

    #[test]
    fn entities() {
        assert_eq!(p("<p>&lt;b&gt; &amp;amp; &#x41;&#66;</p>"), "<b> &amp; AB");
        // nothing for NUL, surrogates and out-of-range numbers; unknown and unfinished stay
        assert_eq!(p("<p>a&#0;b&#xD800;c&#1114112;d</p>"), "abcd");
        assert_eq!(
            p("<p>&bogus; &amp &#99999999999;</p>"),
            "&bogus; &amp &#99999999999;"
        );
    }

    #[test]
    fn escaped_markup_stays_text() {
        let b = parse("<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>");
        assert_eq!(all_text(&b), "<script>alert(1)</script>");
    }

    #[test]
    fn unclosed_and_weird() {
        for raw in [
            "<p>unclosed <b>bold <i>both",
            "</b></i></p></div>text",
            "<a href=\"https://x.example",
            "<p class=\"x",
            "<",
            "<<<<>>>>",
            "<!--",
            "<!-- a",
            "<script>never closed",
            "text <script",
            "&",
            "&#",
            "&#x",
            "<a href=>x</a>",
            "<ul><li>x",
            "\u{0}\u{1}\u{202E}rtl\u{FEFF}",
        ] {
            let _ = parse(raw);
            let _ = describe(raw);
        }
        assert_eq!(p("<p>unclosed <b>bold <i>both"), "unclosed bold both");
        assert_eq!(p("text <script>never closed and <b>hidden"), "text");
        assert_eq!(p("\u{0}x\u{202E}y\u{FEFF}z"), "xyz");
    }

    #[test]
    fn caps() {
        // deep nesting: no stack overflow, depth capped
        let deep = "<div>".repeat(5_000) + "x" + &"</div>".repeat(5_000);
        let t0 = Instant::now();
        assert_eq!(p(&deep), "x");
        let deep = "<b><i><a href=\"https://x.example\">".repeat(1_500) + "deep";
        assert!(p(&deep).contains("deep"));
        let deep = "<ul><li>".repeat(5_000) + "deep";
        let _ = parse(&deep);
        let deep = "> ".repeat(5_000) + "deep";
        let _ = parse(&deep);
        let deep = "- ".repeat(5_000) + "deep";
        let _ = parse(&deep);
        let deep = "[".repeat(20_000) + "x" + &"](https://x.example)".repeat(20_000);
        let _ = parse(&deep);
        let deep = "*".repeat(30_000);
        let _ = parse(&deep);
        let deep = "_a".repeat(30_000);
        let _ = parse(&deep);
        // many blocks and spans
        let many = "<p>a</p>".repeat(20_000);
        let b = parse(&many);
        assert!(b.len() <= MAX_BLOCKS);
        let many = "<b>x</b><i>y</i>".repeat(20_000);
        assert!(all_spans(&parse(&many)).len() <= MAX_SPANS);
        let many = "<li>x</li>".repeat(20_000) + &"<ul><li>x</li></ul>".repeat(20_000);
        let _ = parse(&many);
        // too long: cut, not refused
        let long = "a".repeat(MAX_INPUT * 3);
        assert!(describe(&format!("**bold** {long}")).plain.unwrap().len() <= MAX_INPUT);
        assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    }

    #[test]
    fn junk_finishes_fast() {
        let t0 = Instant::now();
        let big = "<".repeat(1_000_000);
        let _ = describe(&big);
        let _ = parse(&"<a ".repeat(400_000));
        let _ = parse(&"&".repeat(1_000_000));
        let _ = parse(&"&#".repeat(500_000));
        let _ = parse(&"<!--".repeat(250_000));
        let _ = parse(&"<script>".repeat(125_000));
        let _ = parse(&"<p a='".repeat(170_000));
        let _ = parse(&"http://".repeat(140_000));
        let _ = parse(&"https://a.b ".repeat(80_000));
        let _ = parse(&"[a](".repeat(250_000));
        let _ = parse(&"`".repeat(1_000_000));
        let _ = parse(&"![".repeat(500_000));
        assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());
    }

    #[test]
    fn random_bytes_never_panic() {
        // xorshift, so the test is the same every run
        let mut x: u64 = 0x2545F4914F6CDD1D;
        let alphabet: Vec<&str> = vec![
            "<",
            ">",
            "/",
            "a",
            "b",
            "p",
            "href=",
            "\"",
            "'",
            "=",
            "&",
            "#",
            ";",
            "x",
            "script",
            "[",
            "]",
            "(",
            ")",
            "*",
            "_",
            "`",
            "\n",
            " ",
            "-",
            "1.",
            "http://",
            "javascript:",
            "é",
            "\u{0}",
            "\u{10FFFF}",
            "!--",
            "-->",
        ];
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..200 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                s.push_str(alphabet[(x % alphabet.len() as u64) as usize]);
            }
            let b = parse(&s);
            for l in links(&b) {
                assert!(safe_link(&l).is_some());
            }
            let t = all_text(&b);
            assert!(!t.contains('\u{0}'));
            let _ = describe(&s);
        }
        // arbitrary bytes made valid
        for seed in 0..300u64 {
            let mut y = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
            let bytes: Vec<u8> = (0..500)
                .map(|_| {
                    y ^= y << 13;
                    y ^= y >> 7;
                    y ^= y << 17;
                    y as u8
                })
                .collect();
            let _ = describe(&String::from_utf8_lossy(&bytes));
        }
    }

    #[test]
    fn json_shape() {
        let d = describe("Some **bold** text and a [link](https://example.com).");
        let v = serde_json::to_value(d.rich.unwrap()).unwrap();
        assert_eq!(v[0]["type"], "paragraph");
        assert_eq!(v[0]["spans"][1]["bold"], true);
        assert!(v[0]["spans"][0].get("bold").is_none());
        assert_eq!(v[0]["spans"][3]["href"], "https://example.com");
    }
}
