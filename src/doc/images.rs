// SPDX-License-Identifier: GPL-3.0-only
//! Images and comic book archives as pages: each picture is a page, in the archive's natural
//! name order. Picture sizes are read from the files' first bytes, so a 300-page comic opens at
//! once; pictures are decoded by GTK's own loaders on the render workers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use super::archive;
use super::pool::{self, Backend, JobKey, Pixels};
use crate::i18n::t;
use crate::picsize;

const TOO_LARGE: &str = "This picture is too large to show here";
const JPEG_XL: &str = "JPEG XL pictures can't be shown";

/// Why a picture inside a book or a comic isn't decoded, if it isn't: JPEG XL, too many pixels, or a kind whose size can't be read.
pub fn refused(b: &[u8]) -> Option<&'static str> {
    let large = || picsize::size(b).is_some_and(|(w, h)| !picsize::fits(w, h, picsize::OWN));
    (!picsize::opens(b, picsize::OWN)).then(|| if picsize::jpeg_xl(b) { JPEG_XL } else if large() { TOO_LARGE } else { "Can't show this picture" })
}

/// Pictures bigger than this aren't read (a broken or hostile file).
const MAX_IMAGE: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum ImgSrc {
    File(PathBuf),
    Entry(Arc<PathBuf>, String),
}

fn be16(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32)
}
fn le16(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32)
}
fn le24(b: &[u8], i: usize) -> Option<u32> {
    Some(*b.get(i)? as u32 | (*b.get(i + 1)? as u32) << 8 | (*b.get(i + 2)? as u32) << 16)
}

/// A picture's size from its first bytes: PNG, JPEG, GIF, WebP and BMP.
pub fn size_of(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
        return Some((w, h)).filter(|(w, h)| *w > 0 && *h > 0);
    }
    if b.starts_with(b"GIF8") {
        return Some((le16(b, 6)?, le16(b, 8)?)).filter(|(w, h)| *w > 0 && *h > 0);
    }
    if b.starts_with(b"BM") && b.len() >= 26 {
        let w = i32::from_le_bytes(b[18..22].try_into().ok()?);
        let h = i32::from_le_bytes(b[22..26].try_into().ok()?);
        return Some((w.unsigned_abs(), h.unsigned_abs())).filter(|(w, h)| *w > 0 && *h > 0);
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return match b.get(12..16)? {
            b"VP8 " => Some((le16(b, 26)? & 0x3fff, le16(b, 28)? & 0x3fff)),
            b"VP8L" => {
                let (b0, b1, b2, b3) = (*b.get(21)? as u32, *b.get(22)? as u32, *b.get(23)? as u32, *b.get(24)? as u32);
                Some((1 + (b0 | (b1 & 0x3f) << 8), 1 + (b1 >> 6 | b2 << 2 | (b3 & 0xf) << 10)))
            }
            b"VP8X" => Some((1 + le24(b, 24)?, 1 + le24(b, 27)?)),
            _ => None,
        };
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            if m == 0xFF {
                i += 1;
                continue;
            }
            if (0xD0..=0xD9).contains(&m) || m == 0x01 {
                i += 2;
                continue;
            }
            let len = be16(b, i + 2)? as usize;
            if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                let (h, w) = (be16(b, i + 5)?, be16(b, i + 7)?);
                return Some((w, h)).filter(|(w, h)| *w > 0 && *h > 0);
            }
            i += 2 + len;
        }
    }
    None
}

/// Decodes a picture into premultiplied BGRA (cairo's ARGB32).
fn decode(bytes: Vec<u8>) -> Option<(i32, i32, usize, Vec<u8>)> {
    if !picsize::opens(&bytes, picsize::OWN) {
        return None;
    }
    let _turn = picsize::turn_for(&bytes);
    let tex = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()?;
    let mut d = gdk::TextureDownloader::new(&tex);
    d.set_format(gdk::MemoryFormat::B8g8r8a8Premultiplied);
    let (data, stride) = d.download_bytes();
    Some((tex.width(), tex.height(), stride, data.to_vec()))
}

fn read_src(src: &ImgSrc) -> Option<Vec<u8>> {
    match src {
        ImgSrc::File(p) => {
            if std::fs::metadata(p).ok()?.len() as usize > MAX_IMAGE {
                return None;
            }
            std::fs::read(p).ok()
        }
        ImgSrc::Entry(a, n) => archive::read(a, n, MAX_IMAGE),
    }
}

fn is_picture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or("");
    !base.starts_with('.') && !lower.contains("__macosx/") && super::IMAGE_EXTS.iter().any(|e| lower.ends_with(&format!(".{e}")))
}

/// The pages of a comic book archive and their sizes (in pixels, used as points).
pub fn open_comic(path: &Path) -> Result<(Vec<ImgSrc>, Vec<(f64, f64)>), String> {
    let arc = Arc::new(path.to_path_buf());
    let mut found: Vec<(String, Option<(u32, u32)>)> = vec![];
    let ok = archive::walk(path, |name, e| {
        if is_picture(name) {
            let head = e.read(256 * 1024);
            found.push((name.to_string(), size_of(&head)));
        }
        true
    });
    if !ok {
        return Err(String::new());
    }
    found.sort_by(|a, b| archive::natural_cmp(&a.0, &b.0));
    if found.is_empty() {
        return Err(String::new());
    }
    let mut sizes = vec![];
    let mut last = (1000.0, 1500.0);
    for (name, s) in &found {
        let s = match s {
            // Its page only has the sentence: as large as the page before, or the others become specks.
            Some((w, h)) if picsize::pixels(*w, *h) > picsize::OWN => last,
            Some((w, h)) => (*w as f64, *h as f64),
            // A format whose size [size_of] doesn't tell (AVIF): decode it once.
            None => archive::read(path, name, MAX_IMAGE).and_then(decode).map(|(w, h, _, _)| (w as f64, h as f64)).unwrap_or(last),
        };
        last = s;
        sizes.push(s);
    }
    Ok((found.into_iter().map(|(n, _)| ImgSrc::Entry(arc.clone(), n)).collect(), sizes))
}

/// A single picture as a one-page document.
pub fn open_image(path: &Path) -> Result<(Vec<ImgSrc>, Vec<(f64, f64)>), String> {
    let src = ImgSrc::File(path.to_path_buf());
    let head = {
        use std::io::Read;
        let mut b = vec![0u8; 256 * 1024];
        let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut b)).map_err(|e| e.to_string())?;
        b.truncate(n);
        b
    };
    if picsize::jpeg_xl(&head) {
        return Err(t(JPEG_XL).into());
    }
    if picsize::size(&head).is_some_and(|(w, h)| picsize::pixels(w, h) > picsize::OWN) {
        return Err(t(TOO_LARGE).into());
    }
    let size = match size_of(&head) {
        Some((w, h)) => (w as f64, h as f64),
        None => read_src(&src).and_then(decode).map(|(w, h, _, _)| (w as f64, h as f64)).ok_or_else(String::new)?,
    };
    Ok((vec![src], vec![size]))
}

/// A page whose picture isn't opened says so.
fn sentence(cr: &gtk::cairo::Context, (w, h): (f64, f64), text: &str) {
    cr.set_source_rgb(0.35, 0.35, 0.35);
    cr.set_font_size(100.0);
    let Ok(e) = cr.text_extents(text) else { return };
    cr.set_font_size(100.0 * w * 0.8 / e.width().max(1.0));
    cr.move_to(w * 0.1, h / 2.0);
    let _ = cr.show_text(text);
}

struct Decoded {
    page: usize,
    surface: gtk::cairo::ImageSurface,
}

pub struct Renderer {
    pages: Arc<Vec<ImgSrc>>,
    sizes: Arc<Vec<(f64, f64)>>,
    cache: Vec<Decoded>,
}
// The cairo surfaces never leave the worker thread that made them.
unsafe impl Send for Renderer {}

impl Renderer {
    pub fn new(pages: Arc<Vec<ImgSrc>>, sizes: Arc<Vec<(f64, f64)>>) -> Renderer {
        Renderer { pages, sizes, cache: vec![] }
    }
}

impl Backend for Renderer {
    fn render(&mut self, key: JobKey) -> Option<Pixels> {
        let i = key.page();
        let size = *self.sizes.get(i)?;
        let pos = self.cache.iter().position(|d| d.page == i);
        let dec = match pos {
            Some(p) => self.cache.remove(p),
            None => {
                let bytes = read_src(self.pages.get(i)?)?;
                if let Some(why) = refused(&bytes) {
                    return pool::draw_job(key, size, |cr| sentence(cr, size, t(why)));
                }
                let (w, h, stride, data) = decode(bytes)?;
                let surface = gtk::cairo::ImageSurface::create_for_data(data, gtk::cairo::Format::ARgb32, w, h, stride as i32).ok()?;
                Decoded { page: i, surface }
            }
        };
        let (sw, sh) = (dec.surface.width() as f64, dec.surface.height() as f64);
        let out = pool::draw_job(key, size, |cr| {
            // The page is sized from the header; scale if the decoder disagrees.
            cr.scale(size.0 / sw.max(1.0), size.1 / sh.max(1.0));
            let _ = cr.set_source_surface(&dec.surface, 0.0, 0.0);
            cr.source().set_filter(gtk::cairo::Filter::Good);
            let _ = cr.paint();
        });
        self.cache.push(dec);
        if self.cache.len() > 2 {
            self.cache.remove(0);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_xl_and_drawings_say_so() {
        assert_eq!(refused(b"\xFF\x0Arubbish"), Some(JPEG_XL));
        assert_eq!(refused(b"\0\0\0\x0CJXL \r\n\x87\n"), Some(JPEG_XL));
        assert_eq!(refused(b"<svg width=\"9\" height=\"9\"/>"), Some("Can't show this picture"));
        let p = std::env::temp_dir().join(format!("docctrl-jxl-{}.jpg", std::process::id()));
        std::fs::write(&p, b"\xFF\x0Arubbish").unwrap();
        assert_eq!(open_image(&p).err().as_deref(), Some(t(JPEG_XL)));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn sizes_from_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(200u32.to_be_bytes());
        assert_eq!(size_of(&png), Some((300, 200)));
        let gif = b"GIF89a\x2c\x01\xc8\x00";
        assert_eq!(size_of(gif), Some((300, 200)));
        // A minimal JPEG: SOI, an APP0 of 4 bytes, SOF0 with 200 high and 300 wide.
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0xC8, 0x01, 0x2C, 0x03, 0, 0, 0, 0];
        assert_eq!(size_of(&jpg), Some((300, 200)));
        assert_eq!(size_of(b"nothing"), None);
        assert!(is_picture("Comic/p01.JPG"));
        assert!(!is_picture("__MACOSX/p01.jpg"));
        assert!(!is_picture("info.txt"));
    }
}

#[cfg(test)]
mod docs {
    use super::*;

    /// Comic archives made by scripts/make-test-docs.py (and, when there, the same pages as a
    /// 7-zip .cb7 and a tar .cbt).
    #[test]
    fn comics() {
        let Some(d) = hook_os!("DOCCTRL_TEST_DOCS").map(PathBuf::from) else { return };
        for name in ["comic.cbz", "comic.cb7", "comic.cbt"] {
            let p = d.join(name);
            if !p.exists() {
                continue;
            }
            let (pages, sizes) = open_comic(&p).expect(name);
            assert_eq!(pages.len(), 8, "{name}");
            assert_eq!(sizes[0], (800.0, 1200.0));
            let mut r = Renderer::new(Arc::new(pages), Arc::new(sizes));
            let px = r.render(JobKey::Preview { page: 1, rot: 0 }).expect("drawn");
            assert_eq!(px.width, crate::doc::pool::PREVIEW_W);
        }
        let (_, s) = open_image(&d.join("picture.png")).unwrap();
        assert_eq!(s, vec![(1200.0, 800.0)]);
    }
}

#[cfg(test)]
mod fuzz {
    /// Picture headers cut short or made up: the size reader gives up, never panics.
    #[test]
    fn broken_headers_never_panic() {
        let mut x: u64 = 0x1234_5678_9abc_def1;
        let heads: [&[u8]; 5] = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\x01\0", b"\xff\xd8\xff\xc0\0\x11\x08\x01\0\x01\0", b"GIF89a\x01\0\x01\0", b"RIFF\0\0\0\0WEBPVP8X", b"BM\0\0\0\0\0\0\0\0"];
        for round in 0..20000 {
            let mut b = heads[round % heads.len()].to_vec();
            for _ in 0..round % 7 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let i = (x as usize) % (b.len() + 1);
                if x % 3 == 0 {
                    b.truncate(i);
                } else {
                    b.insert(i, (x >> 8) as u8);
                }
            }
            let _ = super::size_of(&b);
        }
    }
}
