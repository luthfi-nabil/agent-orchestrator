//! A small markdown renderer for questions, posts and the plan (mockup: design/mock-md.js).
//! Blocks: headings, paragraphs, bullet and numbered lists, quotes, fenced code. Inline marks
//! (M7-4): `**bold**`, `_italic_` / `*italic*`, `` `code` ``, `[text](url)` and bare web links.
//! A link opens in the browser through `Message::OpenLink`, which only opens web and mail links.

use iced::widget::{column, container, rich_text, row, span};
use iced::{Element, Length, Padding};

use crate::app::Message;
use crate::theme::*;
use crate::ui::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    Plain,
    Bold,
    Italic,
    Code,
    Link(String),
}

/// A run of text with one mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub mark: Mark,
}

fn inl(text: impl Into<String>, mark: Mark) -> Inline {
    Inline {
        text: text.into(),
        mark,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(u8, String),
    Para(Vec<Inline>),
    Bullet(Vec<Inline>),
    Numbered(String, Vec<Inline>),
    Quote(Vec<Inline>),
    Code(String),
}

/// Remove inline marks (headings are drawn bold as a whole).
pub fn plain(s: &str) -> String {
    parse_inline(s).into_iter().map(|i| i.text).collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Index of `pat` in `chars` at or after `from`.
fn find(chars: &[char], from: usize, pat: &[char]) -> Option<usize> {
    if pat.is_empty() || chars.len() < pat.len() || from > chars.len() - pat.len() {
        return None;
    }
    (from..=chars.len() - pat.len()).find(|&i| chars[i..i + pat.len()] == *pat)
}

fn starts_with(chars: &[char], at: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    chars.len() >= at + p.len() && chars[at..at + p.len()] == p[..]
}

fn url_end(chars: &[char], start: usize) -> usize {
    let mut e = start;
    while e < chars.len() && !chars[e].is_whitespace() && chars[e] != '<' && chars[e] != '>' {
        e += 1;
    }
    while e > start && matches!(chars[e - 1], '.' | ',' | ';' | ':' | '!' | '?' | ')' | '"') {
        e -= 1;
    }
    e
}

/// Split one line of text into marked runs. An opener with no closer is plain text.
pub fn parse_inline(src: &str) -> Vec<Inline> {
    let c: Vec<char> = src.chars().collect();
    let mut out: Vec<Inline> = Vec::new();
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            out.push(inl(std::mem::take(buf), Mark::Plain));
        }
    };
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        // `code`
        if ch == '`' {
            if let Some(e) = find(&c, i + 1, &['`']).filter(|&e| e > i + 1) {
                flush(&mut buf, &mut out);
                out.push(inl(c[i + 1..e].iter().collect::<String>(), Mark::Code));
                i = e + 1;
                continue;
            }
        }
        // **bold** and __bold__
        if (ch == '*' || ch == '_') && c.get(i + 1) == Some(&ch) {
            let pat = [ch, ch];
            let starts_ok = ch == '*' || i == 0 || !is_word(c[i - 1]);
            if let Some(e) = find(&c, i + 2, &pat).filter(|&e| e > i + 2 && starts_ok) {
                flush(&mut buf, &mut out);
                out.push(inl(c[i + 2..e].iter().collect::<String>(), Mark::Bold));
                i = e + 2;
                continue;
            }
        }
        // *italic* and _italic_ (an underscore inside a word, as in snake_case, is text)
        if ch == '*' || ch == '_' {
            let starts_ok = i == 0 || !is_word(c[i - 1]);
            let next_ok = c.get(i + 1).is_some_and(|n| !n.is_whitespace() && *n != ch);
            if starts_ok && next_ok {
                let mut from = i + 1;
                let mut found = None;
                while let Some(k) = find(&c, from, &[ch]) {
                    let after_ok = ch == '*' || c.get(k + 1).is_none_or(|n| !is_word(*n));
                    if k > i + 1 && !c[k - 1].is_whitespace() && after_ok {
                        found = Some(k);
                        break;
                    }
                    from = k + 1;
                }
                if let Some(k) = found {
                    flush(&mut buf, &mut out);
                    out.push(inl(c[i + 1..k].iter().collect::<String>(), Mark::Italic));
                    i = k + 1;
                    continue;
                }
            }
        }
        // [text](url)
        if ch == '[' {
            if let Some(close) = find(&c, i + 1, &[']', '(']) {
                if let Some(end) = find(&c, close + 2, &[')']) {
                    let label: String = c[i + 1..close].iter().collect();
                    let url: String = c[close + 2..end].iter().collect();
                    if !label.is_empty() && !url.trim().is_empty() {
                        flush(&mut buf, &mut out);
                        out.push(inl(label, Mark::Link(url.trim().to_owned())));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        // bare http(s) link
        if ch == 'h'
            && (i == 0 || !is_word(c[i - 1]))
            && (starts_with(&c, i, "http://") || starts_with(&c, i, "https://"))
        {
            let e = url_end(&c, i);
            let url: String = c[i..e].iter().collect();
            if url.len() > "https://".len() {
                flush(&mut buf, &mut out);
                out.push(inl(url.clone(), Mark::Link(url)));
                i = e;
                continue;
            }
        }
        buf.push(ch);
        i += 1;
    }
    flush(&mut buf, &mut out);
    out
}

pub fn parse(src: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut code: Option<Vec<String>> = None;
    let flush = |para: &mut Vec<String>, out: &mut Vec<Block>| {
        if !para.is_empty() {
            out.push(Block::Para(parse_inline(&para.join(" "))));
            para.clear();
        }
    };
    for raw in src.lines() {
        let line = raw.trim_end();
        if let Some(buf) = &mut code {
            if line.trim_start().starts_with("```") {
                out.push(Block::Code(buf.join("\n")));
                code = None;
            } else {
                buf.push(line.to_string());
            }
            continue;
        }
        let tl = line.trim_start();
        if tl.starts_with("```") {
            flush(&mut para, &mut out);
            code = Some(Vec::new());
        } else if tl.is_empty() {
            flush(&mut para, &mut out);
        } else if let Some(rest) = heading(tl) {
            flush(&mut para, &mut out);
            out.push(rest);
        } else if let Some(r) = tl.strip_prefix("> ").or_else(|| tl.strip_prefix('>')) {
            flush(&mut para, &mut out);
            out.push(Block::Quote(parse_inline(r.trim())));
        } else if let Some(r) = tl.strip_prefix("- ").or_else(|| tl.strip_prefix("* ")) {
            flush(&mut para, &mut out);
            out.push(Block::Bullet(parse_inline(r.trim())));
        } else if let Some((n, r)) = numbered(tl) {
            flush(&mut para, &mut out);
            out.push(Block::Numbered(n, parse_inline(r.trim())));
        } else {
            para.push(tl.to_string());
        }
    }
    if let Some(buf) = code {
        out.push(Block::Code(buf.join("\n")));
    }
    flush(&mut para, &mut out);
    out
}

fn heading(l: &str) -> Option<Block> {
    let n = l.chars().take_while(|c| *c == '#').count();
    if (1..=4).contains(&n) && l[n..].starts_with(' ') {
        Some(Block::Heading(n as u8, plain(l[n..].trim())))
    } else {
        None
    }
}

fn numbered(l: &str) -> Option<(String, &str)> {
    let d = l.chars().take_while(char::is_ascii_digit).count();
    if d > 0 && d < 4 && l[d..].starts_with(". ") {
        Some((format!("{}.", &l[..d]), &l[d + 2..]))
    } else {
        None
    }
}

/// Draw marked runs as rich text; a click on a link sends `Message::OpenLink`.
fn inline_view<'a>(t: &Tokens, runs: Vec<Inline>, base: iced::Color) -> Element<'a, Message> {
    let spans: Vec<iced::widget::text::Span<'a, String, iced::Font>> = runs
        .into_iter()
        .map(|r| match r.mark {
            Mark::Plain => span(r.text).color(base),
            Mark::Bold => span(r.text).color(base).font(UI_BOLD),
            Mark::Italic => span(r.text).color(base).font(iced::Font {
                style: iced::font::Style::Italic,
                ..UI
            }),
            Mark::Code => span(r.text)
                .color(t.term_fg)
                .font(MONO)
                .background(iced::Background::Color(t.bg_sunken)),
            Mark::Link(u) => span(r.text).color(t.accent).underline(true).link(u),
        })
        .collect();
    rich_text(spans)
        .size(TS_MD)
        .on_link_click(Message::OpenLink)
        .width(Length::Fill)
        .into()
}

pub fn view<'a>(t: &Tokens, src: &str) -> Element<'a, Message> {
    let t = *t;
    let mut col = column![].spacing(SP_2).width(Length::Fill);
    for b in parse(src) {
        let el: Element<'a, Message> = match b {
            Block::Heading(n, s) => {
                let size = match n {
                    1 => TS_XL,
                    2 => TS_LG,
                    _ => TS_MD,
                };
                bold(s, size, t.text).into()
            }
            Block::Para(s) => inline_view(&t, s, t.text),
            Block::Bullet(s) => row![label("•", TS_MD, t.text_muted), inline_view(&t, s, t.text)]
                .spacing(SP_2)
                .padding(Padding::from([0.0, SP_2]))
                .into(),
            Block::Numbered(n, s) => {
                row![label(n, TS_MD, t.text_muted), inline_view(&t, s, t.text)]
                    .spacing(SP_2)
                    .padding(Padding::from([0.0, SP_2]))
                    .into()
            }
            Block::Quote(s) => {
                let bar = t.border_strong;
                row![
                    container(iced::widget::Space::new())
                        .width(Length::Fixed(3.0))
                        .height(Length::Fill)
                        .style(move |_| fill(bar)),
                    inline_view(&t, s, t.text_muted)
                ]
                .spacing(SP_3)
                .height(Length::Shrink)
                .into()
            }
            Block::Code(s) => {
                let (bg, line) = (t.bg_sunken, t.border);
                container(mono(s, TS_SM, t.term_fg))
                    .padding(SP_3)
                    .width(Length::Fill)
                    .style(move |_| boxed(bg, line, R_MD))
                    .into()
            }
        };
        col = col.push(el);
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Vec<Inline> {
        vec![inl(s, Mark::Plain)]
    }

    #[test]
    fn parses_blocks() {
        let b = parse("# Title\n\nsome text\nsecond line\n\n- one\n- two\n1. first\n> quoted\n```\ncode here\n```\n");
        assert_eq!(b[0], Block::Heading(1, "Title".into()));
        assert_eq!(b[1], Block::Para(p("some text second line")));
        assert_eq!(b[2], Block::Bullet(p("one")));
        assert_eq!(b[4], Block::Numbered("1.".into(), p("first")));
        assert_eq!(b[5], Block::Quote(p("quoted")));
        assert_eq!(b[6], Block::Code("code here".into()));
    }

    #[test]
    fn inline_bold_italic_code_and_links_are_marked() {
        // M7-4
        let r = parse_inline("a **bold** b _it_ c *em* d `code` e [site](https://x.io/a) f");
        let marks: Vec<(&str, &Mark)> = r.iter().map(|i| (i.text.as_str(), &i.mark)).collect();
        assert!(marks.contains(&("bold", &Mark::Bold)));
        assert!(marks.contains(&("it", &Mark::Italic)));
        assert!(marks.contains(&("em", &Mark::Italic)));
        assert!(marks.contains(&("code", &Mark::Code)));
        assert!(marks.contains(&("site", &Mark::Link("https://x.io/a".into()))));
        let all: String = r.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(all, "a bold b it c em d code e site f");
    }

    #[test]
    fn bare_urls_link_without_trailing_punctuation() {
        let r = parse_inline("see https://example.com/a?b=1&c=2. Then more");
        let u = "https://example.com/a?b=1&c=2";
        assert_eq!(r[1], inl(u, Mark::Link(u.into())));
        assert_eq!(r[2].text, ". Then more");
    }

    #[test]
    fn unclosed_marks_and_snake_case_stay_plain() {
        assert_eq!(parse_inline("a **b c"), p("a **b c"));
        assert_eq!(parse_inline("my_snake_case_name"), p("my_snake_case_name"));
        assert_eq!(parse_inline("2 * 3 * 4"), p("2 * 3 * 4"));
        assert_eq!(parse_inline("`open"), p("`open"));
    }

    #[test]
    fn code_spans_keep_marks_literal() {
        assert_eq!(parse_inline("`**x**`"), vec![inl("**x**", Mark::Code)]);
    }

    #[test]
    fn marks_survive_in_blocks_and_headings_are_plain() {
        let b = parse("# A **big** one\n\n- do `this`");
        assert_eq!(b[0], Block::Heading(1, "A big one".into()));
        assert_eq!(
            b[1],
            Block::Bullet(vec![inl("do ", Mark::Plain), inl("this", Mark::Code)])
        );
    }

    #[test]
    fn unclosed_fence_keeps_the_code() {
        assert_eq!(parse("```\nx"), vec![Block::Code("x".into())]);
    }
}

/// PRD image references resolve only to bounded pixels already returned by the engine.
pub fn prd_image_key<'a>(id: &str, destination: &'a str) -> Option<&'a str> {
    let key = destination
        .strip_prefix("assets/")?
        .strip_prefix(id)?
        .strip_prefix('/')?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        || key.starts_with('.')
        || key.contains("..")
    {
        return None;
    }
    Some(key)
}

pub fn prd_view<'a>(t: &Tokens, src: &str, ui: &'a crate::prd::PrdUi) -> Element<'a, Message> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut result = column![].spacing(SP_2);
    let mut previous = 0;
    let mut image = None;
    for (event, range) in Parser::new(src).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                result = result.push(view(t, &src[previous..range.start]));
                image = Some((dest_url.into_string(), String::new()));
            }
            Event::Text(text) if image.is_some() => {
                if let Some((_, alt)) = &mut image {
                    alt.push_str(&text);
                }
            }
            Event::End(TagEnd::Image) => {
                if let Some((destination, alt)) = image.take() {
                    let key = ui
                        .open_id
                        .as_deref()
                        .and_then(|id| prd_image_key(id, &destination));
                    let handle = key.and_then(|key| ui.extended.thumbnails.get(key));
                    if let Some(handle) = handle {
                        result = result
                            .push(iced::widget::image(handle.clone()).height(Length::Fixed(160.0)));
                    } else {
                        result = result.push(label(
                            format!("[Image unavailable: {alt}]"),
                            TS_SM,
                            t.text_muted,
                        ));
                    }
                    previous = range.end;
                }
            }
            _ => {}
        }
    }
    result.push(view(t, &src[previous..])).into()
}

#[cfg(test)]
mod prd_image_tests {
    use super::prd_image_key;
    #[test]
    fn prd_images_are_scoped_to_the_active_id_and_single_filename() {
        assert_eq!(
            prd_image_key("PRD-2", "assets/PRD-2/abc.png"),
            Some("abc.png")
        );
        for path in [
            "assets/PRD-1/abc.png",
            "assets/PRD-2/../a.png",
            "assets/PRD-2/a%2fb.png",
            "assets/PRD-2/a:b.png",
            "https://example.com/a.png",
            "assets/PRD-2/a\\b.png",
        ] {
            assert_eq!(prd_image_key("PRD-2", path), None);
        }
    }
}
