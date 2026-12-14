// SPDX-License-Identifier: GPL-3.0-only
//! EPUB e-books, read without a web engine: the book's chapters (XHTML) are turned into headings,
//! paragraphs, lists, quotes, code and pictures, shown as reflowing text in the font and size you
//! choose. Styles, scripts and anything online in the book are ignored.

use std::collections::HashMap;
use std::path::Path;

use super::archive;

/// Books bigger than this aren't read (per file inside, and pictures in total).
const MAX_FILE: usize = 32 * 1024 * 1024;
const MAX_PICTURES: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub sup: bool,
    /// Where it links to (a chapter file and anchor inside the book, or a web address).
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Quote(Vec<Span>),
    Item(u8, Vec<Span>),
    Pre(String),
    /// A picture: its path inside the book, and its description.
    Picture(String, String),
    Rule,
}

#[derive(Clone, Debug, Default)]
pub struct Chapter {
    /// Its path inside the book.
    pub href: String,
    pub blocks: Vec<Block>,
    /// Element ids and the block they start at.
    pub anchors: HashMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TocItem {
    pub title: String,
    pub depth: usize,
    pub chapter: usize,
    pub anchor: Option<String>,
}

#[derive(Default)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub language: String,
    pub publisher: String,
    pub description: String,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocItem>,
    pub pictures: HashMap<String, Vec<u8>>,
}

// ---------- A small, forgiving XML/HTML reader ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Open(String, Vec<(String, String)>, bool),
    Close(String),
    Text(String),
}

fn entity(name: &str) -> Option<String> {
    if let Some(n) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        return u32::from_str_radix(n, 16).ok().and_then(char::from_u32).map(String::from);
    }
    if let Some(n) = name.strip_prefix('#') {
        return n.parse::<u32>().ok().and_then(char::from_u32).map(String::from);
    }
    Some(
        match name {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => "\u{a0}",
            "mdash" => "—",
            "ndash" => "–",
            "hellip" => "…",
            "lsquo" => "‘",
            "rsquo" => "’",
            "ldquo" => "“",
            "rdquo" => "”",
            "laquo" => "«",
            "raquo" => "»",
            "copy" => "©",
            "reg" => "®",
            "trade" => "™",
            "shy" => "\u{ad}",
            "middot" => "·",
            "bull" => "•",
            "eacute" => "é",
            "egrave" => "è",
            "agrave" => "à",
            "euml" => "ë",
            "iuml" => "ï",
            "ouml" => "ö",
            "uuml" => "ü",
            "auml" => "ä",
            "szlig" => "ß",
            "ccedil" => "ç",
            _ => return None,
        }
        .to_string(),
    )
}

pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find(';').filter(|j| *j <= 10).and_then(|j| entity(&after[..j]).map(|e| (j, e))) {
            Some((j, e)) => {
                out.push_str(&e);
                rest = &after[j + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

fn attrs(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let v = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                let v = &s[vs..i.min(b.len())];
                i += 1;
                v
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                &s[vs..i]
            };
            out.push((name, unescape(v)));
        } else {
            out.push((name, String::new()));
        }
    }
    out
}

pub fn tokens(s: &str) -> Vec<Tok> {
    let mut out = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        match rest.find('<') {
            None => {
                out.push(Tok::Text(unescape(rest)));
                break;
            }
            Some(i) => {
                if i > 0 {
                    out.push(Tok::Text(unescape(&rest[..i])));
                }
                rest = &rest[i..];
                if let Some(r) = rest.strip_prefix("<!--") {
                    rest = r.find("-->").map(|j| &r[j + 3..]).unwrap_or("");
                    continue;
                }
                if let Some(r) = rest.strip_prefix("<![CDATA[") {
                    let j = r.find("]]>").unwrap_or(r.len());
                    out.push(Tok::Text(r[..j].to_string()));
                    rest = r.get(j + 3..).unwrap_or("");
                    continue;
                }
                if rest.starts_with("<!") || rest.starts_with("<?") {
                    rest = rest.find('>').map(|j| &rest[j + 1..]).unwrap_or("");
                    continue;
                }
                let Some(j) = rest.find('>') else { break };
                let inner = &rest[1..j];
                rest = &rest[j + 1..];
                if let Some(n) = inner.strip_prefix('/') {
                    out.push(Tok::Close(local(n.trim())));
                    continue;
                }
                let self_close = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let (name, a) = inner.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((inner, ""));
                let name = local(name);
                // Raw text: what's in a script or style is skipped whole.
                if !self_close && (name == "script" || name == "style") {
                    let end = format!("</{name}");
                    let lower = rest.to_ascii_lowercase();
                    rest = lower.find(&end).map(|k| &rest[k..]).and_then(|r| r.find('>').map(|m| &r[m + 1..])).unwrap_or("");
                    continue;
                }
                out.push(Tok::Open(name, attrs(a), self_close));
            }
        }
    }
    out
}

fn attr<'a>(a: &'a [(String, String)], name: &str) -> Option<&'a str> {
    a.iter().find(|(k, _)| k == name || local(k) == name).map(|(_, v)| v.as_str())
}

/// "a/b/../c.png" relative to [base]'s folder, without "..", "." and "#fragment".
pub fn resolve(base: &str, href: &str) -> String {
    let href = percent_decode(href.split('#').next().unwrap_or(""));
    if href.is_empty() {
        return base.to_string();
    }
    let mut parts: Vec<&str> = if href.starts_with('/') { vec![] } else { base.split('/').collect() };
    if !href.starts_with('/') {
        parts.pop();
    }
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // Bytes, not a slice of the text: "%a" before a non-ASCII letter must not split it.
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

// ---------- Chapters ----------

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    anchors: HashMap<String, usize>,
    spans: Vec<Span>,
    /// What the text being collected becomes: Para, Heading(n), Quote, Item(depth).
    kind: Option<Block>,
    bold: u32,
    italic: u32,
    mono: u32,
    sup: u32,
    link: Vec<Option<String>>,
    pre: u32,
    pre_text: String,
    quote: u32,
    list: u8,
    skip: u32,
}

impl Builder {
    fn push_text(&mut self, text: &str) {
        if self.skip > 0 {
            return;
        }
        if self.pre > 0 {
            self.pre_text.push_str(text);
            return;
        }
        let mut t = String::with_capacity(text.len());
        let mut space = self.spans.last().map(|s| s.text.ends_with(' ')).unwrap_or(true);
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !space {
                    t.push(' ');
                    space = true;
                }
            } else {
                t.push(c);
                space = false;
            }
        }
        if t.is_empty() {
            return;
        }
        let link = self.link.iter().rev().find_map(|l| l.clone());
        let span = Span { text: t, bold: self.bold > 0, italic: self.italic > 0, mono: self.mono > 0, sup: self.sup > 0, link };
        if let Some(last) = self.spans.last_mut() {
            if last.bold == span.bold && last.italic == span.italic && last.mono == span.mono && last.sup == span.sup && last.link == span.link {
                last.text.push_str(&span.text);
                return;
            }
        }
        self.spans.push(span);
    }

    fn line_break(&mut self) {
        if let Some(last) = self.spans.last_mut() {
            let t = last.text.trim_end().to_string();
            last.text = t + "\n";
        }
    }

    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        if let Some(f) = spans.first_mut() {
            f.text = f.text.trim_start().to_string();
        }
        if let Some(l) = spans.last_mut() {
            l.text = l.text.trim_end().to_string();
        }
        spans.retain(|s| !s.text.is_empty());
        if spans.is_empty() {
            return;
        }
        let b = match self.kind.take() {
            Some(Block::Heading(n, _)) => Block::Heading(n, spans),
            Some(Block::Item(d, _)) => Block::Item(d, spans),
            _ if self.quote > 0 => Block::Quote(spans),
            _ => Block::Para(spans),
        };
        self.blocks.push(b);
    }

    fn start(&mut self, kind: Option<Block>) {
        self.flush();
        self.kind = kind;
    }
}

/// A chapter's blocks from its XHTML; [href] is its path inside the book (for pictures and links).
pub fn chapter(href: &str, xhtml: &str) -> Chapter {
    let mut b = Builder::default();
    let mut in_body = !xhtml.contains("<body");
    for tok in tokens(xhtml) {
        match tok {
            Tok::Open(name, a, self_close) => {
                if name == "body" {
                    in_body = true;
                }
                if !in_body {
                    continue;
                }
                if let Some(id) = attr(&a, "id").or_else(|| if name == "a" { attr(&a, "name") } else { None }) {
                    // An anchor points at the block being built (or the next one).
                    b.anchors.entry(id.to_string()).or_insert(b.blocks.len());
                }
                match name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => b.start(Some(Block::Heading(name[1..].parse().unwrap_or(2), vec![]))),
                    "p" | "div" | "section" | "article" | "dd" | "dt" | "figcaption" | "caption" | "tr" | "aside" | "header" | "footer" | "center" => b.start(None),
                    "li" => b.start(Some(Block::Item(b.list.max(1), vec![]))),
                    "ul" | "ol" => {
                        b.flush();
                        b.list = b.list.saturating_add(1);
                    }
                    "blockquote" => {
                        b.flush();
                        b.quote += 1;
                    }
                    "pre" => {
                        b.flush();
                        b.pre += 1;
                    }
                    "br" => b.line_break(),
                    "hr" => {
                        b.flush();
                        b.blocks.push(Block::Rule);
                    }
                    "b" | "strong" | "th" => b.bold += 1,
                    "i" | "em" | "cite" | "var" | "dfn" => b.italic += 1,
                    "code" | "tt" | "kbd" | "samp" => b.mono += 1,
                    "sup" => b.sup += 1,
                    "td" => b.push_text(" "),
                    "a" => b.link.push(attr(&a, "href").map(|h| if h.contains("://") || h.starts_with("mailto:") { h.to_string() } else if let Some(frag) = h.strip_prefix('#') { format!("{href}#{frag}") } else { let (p, f) = h.split_once('#').unwrap_or((h, "")); let r = resolve(href, p); if f.is_empty() { r } else { format!("{r}#{f}") } })),
                    "img" | "image" => {
                        let src = attr(&a, "src").or_else(|| attr(&a, "href")).unwrap_or("");
                        if !src.is_empty() && !src.contains("://") {
                            b.flush();
                            b.blocks.push(Block::Picture(resolve(href, src), attr(&a, "alt").unwrap_or("").to_string()));
                        }
                    }
                    "head" | "title" if !self_close => b.skip += 1,
                    _ => {}
                }
                if self_close && name == "a" {
                    b.link.pop();
                }
            }
            Tok::Close(name) => {
                if !in_body {
                    continue;
                }
                match name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article" | "dd" | "dt" | "figcaption" | "caption" | "tr" | "aside" | "header" | "footer" | "center" | "li" => b.flush(),
                    "ul" | "ol" => {
                        b.flush();
                        b.list = b.list.saturating_sub(1);
                    }
                    "blockquote" => {
                        b.flush();
                        b.quote = b.quote.saturating_sub(1);
                    }
                    "pre" => {
                        b.pre = b.pre.saturating_sub(1);
                        if b.pre == 0 {
                            let t = std::mem::take(&mut b.pre_text);
                            let t = t.trim_matches('\n').to_string();
                            if !t.is_empty() {
                                b.blocks.push(Block::Pre(t));
                            }
                        }
                    }
                    "b" | "strong" | "th" => b.bold = b.bold.saturating_sub(1),
                    "i" | "em" | "cite" | "var" | "dfn" => b.italic = b.italic.saturating_sub(1),
                    "code" | "tt" | "kbd" | "samp" => b.mono = b.mono.saturating_sub(1),
                    "sup" => b.sup = b.sup.saturating_sub(1),
                    "a" => {
                        b.link.pop();
                    }
                    "head" | "title" => b.skip = b.skip.saturating_sub(1),
                    "body" => b.flush(),
                    _ => {}
                }
            }
            Tok::Text(t) => {
                if in_body {
                    b.push_text(&t);
                }
            }
        }
    }
    b.flush();
    Chapter { href: href.to_string(), blocks: b.blocks, anchors: b.anchors }
}

// ---------- The book ----------

struct Manifest {
    id: String,
    href: String,
    media: String,
    props: String,
}

fn text_of(toks: &[Tok], from: usize) -> (String, usize) {
    let mut s = String::new();
    let mut depth = 0;
    let mut i = from;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(_, _, false) => depth += 1,
            Tok::Close(_) => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Tok::Text(t) => s.push_str(t),
            _ => {}
        }
        i += 1;
    }
    (s.split_whitespace().collect::<Vec<_>>().join(" "), i)
}

/// The table of contents from an EPUB 3 navigation document.
fn nav_toc(base: &str, xhtml: &str, index: &dyn Fn(&str) -> Option<usize>) -> Vec<TocItem> {
    let toks = tokens(xhtml);
    let mut out = vec![];
    let mut in_toc = false;
    let mut nav_depth = 0;
    let mut depth = 0usize;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(n, a, _) if n == "nav" => {
                nav_depth += 1;
                if attr(a, "epub:type").or_else(|| attr(a, "type")).is_some_and(|t| t.contains("toc")) || attr(a, "role").is_some_and(|r| r == "doc-toc") {
                    in_toc = true;
                }
            }
            Tok::Close(n) if n == "nav" => {
                nav_depth -= 1;
                if nav_depth == 0 && in_toc {
                    break;
                }
            }
            Tok::Open(n, _, false) if in_toc && n == "ol" => depth += 1,
            Tok::Close(n) if in_toc && n == "ol" => depth = depth.saturating_sub(1),
            Tok::Open(n, a, false) if in_toc && n == "a" => {
                let href = attr(a, "href").unwrap_or("").to_string();
                let (title, end) = text_of(&toks, i + 1);
                let target = resolve(base, &href);
                if let Some(ch) = index(&target) {
                    out.push(TocItem { title, depth: depth.saturating_sub(1), chapter: ch, anchor: href.split_once('#').map(|(_, f)| f.to_string()) });
                }
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The table of contents from an EPUB 2 NCX file.
fn ncx_toc(base: &str, xml: &str, index: &dyn Fn(&str) -> Option<usize>) -> Vec<TocItem> {
    let toks = tokens(xml);
    let mut out = vec![];
    let mut depth = 0usize;
    let mut title = String::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(n, _, false) if n == "navpoint" => {
                depth += 1;
                title.clear();
            }
            Tok::Close(n) if n == "navpoint" => depth = depth.saturating_sub(1),
            Tok::Open(n, _, false) if n == "text" && depth > 0 && title.is_empty() => {
                let (t, end) = text_of(&toks, i + 1);
                title = t;
                i = end;
            }
            Tok::Open(n, a, _) if n == "content" && depth > 0 => {
                let src = attr(a, "src").unwrap_or("");
                if let Some(ch) = index(&resolve(base, src)) {
                    out.push(TocItem { title: title.clone(), depth: depth - 1, chapter: ch, anchor: src.split_once('#').map(|(_, f)| f.to_string()) });
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The error of [open] for a book that is cut off or corrupt part-way.
pub const INCOMPLETE: &str = "incomplete";

pub fn open(path: &Path) -> Result<Book, String> {
    // Every text file in one pass, pictures as well (up to a limit).
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    let mut pictures: HashMap<String, Vec<u8>> = HashMap::new();
    let mut picture_bytes = 0;
    let (ok, damaged) = archive::walk_checked(path, |name, e| {
        let lower = name.to_ascii_lowercase();
        let picture = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".bmp"].iter().any(|x| lower.ends_with(x));
        if picture {
            if picture_bytes < MAX_PICTURES && !lower.ends_with(".svg") {
                let b = e.read(MAX_FILE);
                picture_bytes += b.len();
                pictures.insert(name.to_string(), b);
            }
        } else if [".xhtml", ".html", ".htm", ".xml", ".opf", ".ncx"].iter().any(|x| lower.ends_with(x)) {
            files.insert(name.to_string(), e.read(MAX_FILE));
        }
        true
    });
    if !ok {
        return Err(String::new());
    }
    // Cut off (a download that stopped) or corrupt: chapters would be missing or blank.
    if damaged {
        return Err(INCOMPLETE.to_string());
    }
    let text = |n: &str| files.get(n).map(|b| String::from_utf8_lossy(b).to_string());
    let container = text("META-INF/container.xml").ok_or_else(String::new)?;
    let opf_path = tokens(&container).into_iter().find_map(|t| match t {
        Tok::Open(n, a, _) if n == "rootfile" => attr(&a, "full-path").map(|s| s.to_string()),
        _ => None,
    });
    let opf_path = opf_path.ok_or_else(String::new)?;
    let opf = text(&opf_path).ok_or_else(String::new)?;
    let toks = tokens(&opf);
    let mut book = Book::default();
    let mut manifest: Vec<Manifest> = vec![];
    let mut spine: Vec<String> = vec![];
    let mut ncx_id = None;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(n, a, sc) => match n.as_str() {
                "title" | "creator" | "language" | "publisher" | "description" if !sc => {
                    let (t, end) = text_of(&toks, i + 1);
                    let slot = match n.as_str() {
                        "title" => &mut book.title,
                        "creator" => &mut book.author,
                        "language" => &mut book.language,
                        "publisher" => &mut book.publisher,
                        _ => &mut book.description,
                    };
                    if slot.is_empty() {
                        *slot = t;
                    }
                    i = end;
                }
                "item" => manifest.push(Manifest {
                    id: attr(a, "id").unwrap_or("").to_string(),
                    href: resolve(&opf_path, attr(a, "href").unwrap_or("")),
                    media: attr(a, "media-type").unwrap_or("").to_string(),
                    props: attr(a, "properties").unwrap_or("").to_string(),
                }),
                "spine" => ncx_id = attr(a, "toc").map(|s| s.to_string()),
                "itemref" => spine.push(attr(a, "idref").unwrap_or("").to_string()),
                _ => {}
            },
            _ => {}
        }
        i += 1;
    }
    // A description may be HTML itself.
    book.description = tokens(&book.description).into_iter().filter_map(|t| if let Tok::Text(s) = t { Some(s) } else { None }).collect::<String>();
    for id in &spine {
        let Some(m) = manifest.iter().find(|m| &m.id == id) else { continue };
        if !m.media.contains("html") && !m.href.ends_with("html") && !m.href.ends_with(".htm") {
            continue;
        }
        let Some(x) = text(&m.href) else { continue };
        book.chapters.push(chapter(&m.href, &x));
    }
    if book.chapters.is_empty() {
        return Err(String::new());
    }
    let hrefs: Vec<String> = book.chapters.iter().map(|c| c.href.clone()).collect();
    let index = |h: &str| hrefs.iter().position(|x| x == h);
    if let Some(nav) = manifest.iter().find(|m| m.props.split_whitespace().any(|p| p == "nav")) {
        if let Some(x) = text(&nav.href) {
            book.toc = nav_toc(&nav.href, &x, &index);
        }
    }
    if book.toc.is_empty() {
        let ncx = ncx_id.and_then(|id| manifest.iter().find(|m| m.id == id)).or_else(|| manifest.iter().find(|m| m.media.contains("ncx")));
        if let Some(n) = ncx {
            if let Some(x) = text(&n.href) {
                book.toc = ncx_toc(&n.href, &x, &index);
            }
        }
    }
    book.pictures = pictures;
    Ok(book)
}

impl Book {
    /// The chapter and block a link inside the book points at.
    pub fn locate(&self, link: &str) -> Option<(usize, usize)> {
        let (file, frag) = link.split_once('#').unwrap_or((link, ""));
        let ch = self.chapters.iter().position(|c| c.href == file)?;
        let block = if frag.is_empty() { 0 } else { self.chapters[ch].anchors.get(frag).copied().unwrap_or(0) };
        Some((ch, block))
    }
    /// A chapter's title from the table of contents, else its first heading.
    pub fn chapter_title(&self, ch: usize) -> String {
        if let Some(t) = self.toc.iter().find(|t| t.chapter == ch && t.anchor.is_none()).or_else(|| self.toc.iter().find(|t| t.chapter == ch)) {
            return t.title.clone();
        }
        self.chapters.get(ch).and_then(|c| c.blocks.iter().find_map(|b| if let Block::Heading(_, s) = b { Some(s.iter().map(|x| x.text.as_str()).collect::<String>()) } else { None })).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xhtml_to_blocks() {
        let x = r#"<?xml version="1.0"?><html><head><title>T</title><style>p{color:red}</style></head><body>
            <h1 id="c1">Chapter &amp; One</h1>
            <p>Some <b>bold</b>   and <i>italic</i> text.<br/>Next line.</p>
            <ul><li>One</li><li>Two <a href="ch2.xhtml#x">link</a></li></ul>
            <blockquote><p>Quoted</p></blockquote>
            <pre>  code
  more</pre>
            <img src="../img/a.png" alt="A picture"/>
            <script>alert(1)</script><hr/></body></html>"#;
        let c = chapter("OEBPS/text/ch1.xhtml", x);
        assert_eq!(c.blocks[0], Block::Heading(1, vec![Span { text: "Chapter & One".into(), ..Default::default() }]));
        let Block::Para(p) = &c.blocks[1] else { panic!() };
        assert_eq!(p.iter().map(|s| s.text.as_str()).collect::<String>(), "Some bold and italic text.\nNext line.");
        assert!(p[1].bold && p[3].italic);
        assert!(matches!(&c.blocks[2], Block::Item(1, _)));
        let Block::Item(_, s) = &c.blocks[3] else { panic!() };
        assert_eq!(s[1].link.as_deref(), Some("OEBPS/text/ch2.xhtml#x"));
        assert!(matches!(&c.blocks[4], Block::Quote(_)));
        assert_eq!(c.blocks[5], Block::Pre("  code\n  more".into()));
        assert_eq!(c.blocks[6], Block::Picture("OEBPS/img/a.png".into(), "A picture".into()));
        assert_eq!(c.blocks[7], Block::Rule);
        assert_eq!(c.blocks.len(), 8);
        assert_eq!(c.anchors.get("c1"), Some(&0));
    }

    #[test]
    fn paths_and_entities() {
        assert_eq!(resolve("OEBPS/content.opf", "text/ch%201.xhtml#a"), "OEBPS/text/ch 1.xhtml");
        assert_eq!(resolve("a/b/c.xhtml", "../d.png"), "a/d.png");
        assert_eq!(unescape("&lt;&#65;&#x42;&unknown;&amp;"), "<AB&unknown;&");
    }

    #[test]
    fn tocs() {
        let nav = r#"<html><body><nav epub:type="toc"><ol><li><a href="a.xhtml">First</a><ol><li><a href="b.xhtml#s">Sub</a></li></ol></li></ol></nav><nav epub:type="landmarks"><ol><li><a href="a.xhtml">X</a></li></ol></nav></body></html>"#;
        let idx = |h: &str| ["OEBPS/a.xhtml", "OEBPS/b.xhtml"].iter().position(|x| *x == h);
        let t = nav_toc("OEBPS/nav.xhtml", nav, &idx);
        assert_eq!(t.len(), 2);
        assert_eq!((t[1].title.as_str(), t[1].depth, t[1].chapter, t[1].anchor.as_deref()), ("Sub", 1, 1, Some("s")));
        let ncx = r#"<ncx><navMap><navPoint><navLabel><text>One</text></navLabel><content src="a.xhtml"/><navPoint><navLabel><text>Two</text></navLabel><content src="b.xhtml"/></navPoint></navPoint></navMap></ncx>"#;
        let t = ncx_toc("OEBPS/toc.ncx", ncx, &idx);
        assert_eq!(t.iter().map(|x| (x.title.as_str(), x.depth)).collect::<Vec<_>>(), vec![("One", 0), ("Two", 1)]);
    }
}

#[cfg(test)]
mod book {
    #[test]
    fn test_book() {
        let Some(d) = hook_os!("DOCCTRL_TEST_DOCS").map(std::path::PathBuf::from) else { return };
        let b = super::open(&d.join("book.epub")).expect("opens");
        assert_eq!(b.title, "The Test Book");
        assert_eq!(b.author, "Alex Example");
        assert_eq!(b.description, "A synthetic book for tests.");
        assert_eq!(b.chapters.len(), 3);
        assert_eq!(b.toc.len(), 3);
        assert!(b.pictures.contains_key("OEBPS/images/cover.png"));
        assert_eq!(b.locate("OEBPS/text/ch3.xhtml#c3"), Some((2, 0)));
        assert_eq!(b.chapter_title(1), "Chapter 2");
    }

    /// A book cut off anywhere (a stopped download) never opens as blank or missing chapters.
    #[test]
    fn truncated_book() {
        let Some(d) = hook_os!("DOCCTRL_TEST_DOCS").map(std::path::PathBuf::from) else { return };
        let full = std::fs::read(d.join("book.epub")).unwrap();
        let dir = std::env::temp_dir().join(format!("docctrl-trunc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cut.epub");
        for cut in (40..full.len()).step_by(97) {
            std::fs::write(&p, &full[..cut]).unwrap();
            match super::open(&p) {
                Err(_) => {}
                Ok(b) => {
                    // Only possible when everything the book needs came before the cut.
                    assert_eq!(b.chapters.len(), 3, "cut at {cut}");
                    assert!(b.chapters.iter().all(|c| !c.blocks.is_empty()), "cut at {cut}");
                }
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod fuzz {
    //! Broken and hostile book text: every parser must give up gracefully, never panic.
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    const SEEDS: [&str; 6] = [
        r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>T&amp;é</title></head><body><h1 id="a">Één</h1><p class="x">Tekst &hellip; &#233; &#x1F600; <a href="ch%C3%A92.xhtml#n1">link</a><img src="../img/a%20b.png" alt="é"/><br/></p><ol><li>één</li></ol><table><tr><td>1</td></tr></table></body></html>"#,
        r#"<nav epub:type="toc"><ol><li><a href="text/ch1.xhtml">Één</a><ol><li><a href="text/ch1.xhtml#s">Sub</a></li></ol></li></ol></nav>"#,
        r#"<ncx><navMap><navPoint id="n1" playOrder="1"><navLabel><text>Ch&amp;1</text></navLabel><content src="ch1.xhtml%23x"/><navPoint><navLabel><text>ж</text></navLabel><content src="../ch2.xhtml"/></navPoint></navPoint></navMap></ncx>"#,
        "<p>日本語のテキスト<ruby>漢<rt>かん</rt></ruby>&nbsp;🙂 RTL: مرحبا</p>",
        "<<<>>>&&&;;; <a href='x' b=\"y\" c=z d><!-- c --><![CDATA[ x ]]><?pi?>",
        "%%%%e%9%zz%C3%%A9%a\u{e9}%\u{1F600}",
    ];

    fn mutate(r: &mut Rng, s: &str) -> String {
        let mut c: Vec<char> = s.chars().collect();
        for _ in 0..1 + r.below(8) {
            let i = r.below(c.len() + 1);
            match r.below(6) {
                0 if !c.is_empty() => {
                    c.remove(i.min(c.len() - 1));
                }
                1 => c.insert(i, ['<', '>', '&', ';', '%', '"', '\'', '/', '=', '#', 'é', '😀', 'ж', '\0'][r.below(14)]),
                2 => {
                    let cut = r.below(c.len() + 1);
                    c.truncate(cut);
                }
                3 if !c.is_empty() => {
                    let j = r.below(c.len());
                    let k = (j + r.below(40)).min(c.len());
                    let dup: Vec<char> = c[j..k].to_vec();
                    for (n, ch) in dup.into_iter().enumerate() {
                        c.insert((i + n).min(c.len()), ch);
                    }
                }
                4 => {
                    for _ in 0..r.below(300) {
                        c.insert(i.min(c.len()), '<');
                    }
                }
                _ => c.insert(i, char::from_u32(r.next() as u32 % 0x30000).unwrap_or('?')),
            }
        }
        c.into_iter().collect()
    }

    #[test]
    fn hostile_text_never_panics() {
        let mut r = Rng(0x5eed_1234_abcd_0001);
        let index = |h: &str| if h.len() % 3 == 0 { Some(h.len() % 5) } else { None };
        for round in 0..6000 {
            let seed = SEEDS[round % SEEDS.len()];
            let s = mutate(&mut r, seed);
            let _ = unescape(&s);
            let _ = tokens(&s);
            let _ = attrs(&s);
            let _ = chapter("OEBPS/text/ch1.xhtml", &s);
            let _ = resolve("OEBPS/text/ch1.xhtml", &s);
            let _ = resolve(&s, "../x.xhtml#a");
            let _ = percent_decode(&s);
            let _ = nav_toc("OEBPS/nav.xhtml", &s, &index);
            let _ = ncx_toc("OEBPS/toc.ncx", &s, &index);
        }
        assert_eq!(percent_decode("%a\u{e9}%C3%A9"), "%a\u{e9}\u{e9}");
    }
}
