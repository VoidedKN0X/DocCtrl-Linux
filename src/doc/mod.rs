// SPDX-License-Identifier: GPL-3.0-only
//! Documents: PDFs through poppler (the library the phone's own document viewers use), comic book
//! archives and images through libarchive and GTK's image loaders, and EPUB e-books (read here,
//! shown as reflowing text). Pages are drawn on worker threads ([pool]).

pub mod archive;
pub mod epub;
pub mod images;
pub mod pdf;
pub mod pool;

/// A rectangle on a page, in points from the page's top left corner (as the page is shown before
/// DocCtrl's own rotation).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x1.min(self.x2) && x <= self.x1.max(self.x2) && y >= self.y1.min(self.y2) && y <= self.y1.max(self.y2)
    }
    /// The distance from a point to the rectangle (0 inside).
    pub fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.x1.min(self.x2) - x).max(0.0).max(x - self.x1.max(self.x2));
        let dy = (self.y1.min(self.y2) - y).max(0.0).max(y - self.y1.max(self.y2));
        (dx * dx + dy * dy).sqrt()
    }
    pub fn grow(&self, by: f64) -> Rect {
        Rect { x1: self.x1.min(self.x2) - by, y1: self.y1.min(self.y2) - by, x2: self.x1.max(self.x2) + by, y2: self.y1.max(self.y2) + by }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Epub,
    Comic,
    Image,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Pdf => "pdf",
            Kind::Epub => "epub",
            Kind::Comic => "comic",
            Kind::Image => "image",
        }
    }
    pub fn from_name(n: &str) -> Kind {
        match n {
            "epub" => Kind::Epub,
            "comic" => Kind::Comic,
            "image" => Kind::Image,
            _ => Kind::Pdf,
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Pdf => "x-office-document-symbolic",
            Kind::Epub => "docctrl-book-symbolic",
            Kind::Comic => "docctrl-comic-symbolic",
            Kind::Image => "image-x-generic-symbolic",
        }
    }
}

pub const IMAGE_EXTS: [&str; 10] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "avif", "jxl"];
pub const COMIC_EXTS: [&str; 4] = ["cbz", "cbr", "cb7", "cbt"];

/// What a file is, from its name (and its first bytes when the name doesn't say).
pub fn kind_for(name: &str, head: Option<&[u8]>) -> Option<Kind> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => return Some(Kind::Pdf),
        "epub" => return Some(Kind::Epub),
        e if COMIC_EXTS.contains(&e) => return Some(Kind::Comic),
        e if IMAGE_EXTS.contains(&e) => return Some(Kind::Image),
        _ => {}
    }
    let h = head?;
    if h.len() >= 5 && h.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return Some(Kind::Pdf);
    }
    if h.starts_with(b"PK\x03\x04") {
        return Some(if h.windows(20).any(|w| w == b"application/epub+zip") { Kind::Epub } else { Kind::Comic });
    }
    if h.starts_with(b"Rar!") || h.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Some(Kind::Comic);
    }
    if images::size_of(h).is_some() {
        return Some(Kind::Image);
    }
    None
}

/// Files the library lists.
pub fn listed(name: &str) -> Option<Kind> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "pdf" => Some(Kind::Pdf),
        "epub" => Some(Kind::Epub),
        e if COMIC_EXTS.contains(&e) => Some(Kind::Comic),
        _ => None,
    }
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A page (0-based), with the point to show at the top left, in points from the page's top.
    Page { page: usize, top: Option<f64>, left: Option<f64> },
    /// A named destination, looked up in the document.
    Named(String),
    /// A web page or e-mail address: asked about first.
    Uri(String),
    /// Another file: not followed.
    Remote(String),
    /// Starting a program: never done.
    Launch(String),
    /// JavaScript: never run.
    Script,
    /// NextPage, PrevPage, FirstPage, LastPage, GoBack, GoForward, Find, Print, ...
    Action(String),
    None,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_for("a.PDF", None), Some(Kind::Pdf));
        assert_eq!(kind_for("x.cbz", None), Some(Kind::Comic));
        assert_eq!(kind_for("noext", Some(b"%PDF-1.7\n")), Some(Kind::Pdf));
        assert_eq!(kind_for("noext", Some(b"PK\x03\x04....mimetypeapplication/epub+zip")), Some(Kind::Epub));
        assert_eq!(kind_for("noext", Some(b"hello")), None);
        assert_eq!(listed("photo.jpg"), None);
    }

    #[test]
    fn rects() {
        let r = Rect { x1: 10.0, y1: 10.0, x2: 20.0, y2: 30.0 };
        assert!(r.contains(15.0, 20.0));
        assert_eq!(r.distance(25.0, 20.0), 5.0);
    }
}
