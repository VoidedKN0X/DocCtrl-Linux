// SPDX-License-Identifier: GPL-3.0-only
//! Recent documents, each with the page you were on, its zoom, rotation and your bookmarks, in
//! ~/.local/share/docctrl/recents.json, and a small picture of its first page in the cache. Both
//! are encrypted at rest ([sealed]), as on Android. Nothing is written while "Remember recent
//! documents" is off.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::data::{paths, sealed};

pub const MAX: usize = 200;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Bookmark {
    /// Page index (0-based).
    pub page: usize,
    pub title: String,
    pub created: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Recent {
    pub uri: String,
    pub name: String,
    /// pdf, epub, comic or image.
    pub kind: String,
    pub pages: usize,
    /// The page you were on (0-based); e-books: the chapter.
    pub page: usize,
    /// width, page or free (a zoom of your own).
    pub fit: String,
    pub zoom: f64,
    /// Quarter turns clockwise.
    pub rotation: u8,
    /// This document's own scrolling (continuous/single), when changed from the menu.
    pub scroll: Option<String>,
    /// This document's own page colours, when changed from the menu.
    pub colours: Option<String>,
    /// E-books: where you were, as a fraction of the book.
    pub position: f64,
    pub opened: i64,
    pub bookmarks: Vec<Bookmark>,
}

impl Default for Recent {
    fn default() -> Self {
        Recent { uri: String::new(), name: String::new(), kind: "pdf".into(), pages: 0, page: 0, fit: String::new(), zoom: 1.0, rotation: 0, scroll: None, colours: None, position: 0.0, opened: 0, bookmarks: vec![] }
    }
}

struct Store {
    list: Vec<Recent>,
    /// The file is sealed and the keyring can't be reached: nothing is written until it opens.
    locked: bool,
    tried: std::time::Instant,
}

static CACHE: Mutex<Option<Store>> = Mutex::new(None);

pub fn path() -> PathBuf {
    paths::files_dir().join("recents.json")
}

fn read_file() -> Store {
    let (list, locked) = match sealed::read(&path()) {
        sealed::Read::Data(b) => {
            // One damaged entry costs only itself; the whole file is kept first (intact.rs).
            let (list, state) = crate::intact::parse::<Vec<Recent>>(&path(), &b);
            (list.into_iter().filter(|r| !r.uri.is_empty()).collect(), state == crate::intact::State::Untouchable)
        }
        sealed::Read::Missing => (vec![], false),
        sealed::Read::Locked => (vec![], true),
    };
    Store { list, locked, tried: std::time::Instant::now() }
}

fn store<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    let mut c = CACHE.lock().unwrap();
    let s = c.get_or_insert_with(read_file);
    // The keyring may answer by now: what's on disk comes back, and what was opened meanwhile
    // (kept in memory only) goes on top.
    if s.locked && (TRY_NOW.swap(false, Ordering::SeqCst) || s.tried.elapsed() > std::time::Duration::from_secs(30)) {
        let mut fresh = read_file();
        if !fresh.locked {
            // (A document opened meanwhile began without what was kept of it: both together are what is known of it.)
            for m in &mut s.list {
                if let Some(i) = fresh.list.iter().position(|r| r.uri == m.uri) {
                    joined(m, fresh.list.remove(i));
                }
            }
            JOINED.store(true, Ordering::SeqCst);
            if !s.list.is_empty() {
                fresh.list.append(&mut s.list);
                trim(&mut fresh.list);
                let _ = sealed::write(&path(), &serde_json::to_vec(&fresh.list).unwrap_or_default());
            }
        } else {
            fresh.list = std::mem::take(&mut s.list);
        }
        *s = fresh;
    }
    f(s)
}

fn with<T>(f: impl FnOnce(&mut Vec<Recent>) -> T) -> T {
    store(|s| f(&mut s.list))
}

/// Changes the list and writes it (not while the file on disk can't be opened: see [sealed]).
fn change(f: impl FnOnce(&mut Vec<Recent>)) {
    store(|s| {
        f(&mut s.list);
        if s.locked {
            return;
        }
        if s.list.is_empty() {
            sealed::remove(&path());
        } else {
            let _ = sealed::write(&path(), &serde_json::to_vec(&s.list).unwrap_or_default());
        }
    });
}

/// The list was read late, and what was opened before that is in it now: the screens are to be told.
static JOINED: AtomicBool = AtomicBool::new(false);

/// [m] was made while the list couldn't be read, [old] is what the list had of the same document: its bookmarks stay (a
/// newer one on the same page is the one that counts), its place unless reading went on in it, and its look unless that
/// was changed by hand (only then [m] has one: see `save_state` of the reader).
fn joined(m: &mut Recent, old: Recent) {
    let new: Vec<Bookmark> = std::mem::take(&mut m.bookmarks);
    m.bookmarks = old.bookmarks.into_iter().filter(|b| !new.iter().any(|n| n.page == b.page)).collect();
    m.bookmarks.extend(new);
    if m.page == 0 && m.position == 0.0 {
        (m.page, m.position) = (old.page, old.position);
    }
    if m.fit.is_empty() {
        (m.fit, m.zoom, m.rotation) = (old.fit, old.zoom, old.rotation);
    }
    m.scroll = m.scroll.take().or(old.scroll);
    m.colours = m.colours.take().or(old.colours);
    if m.name.is_empty() {
        (m.name, m.pages, m.kind) = (old.name, old.pages, old.kind);
    }
    m.opened = m.opened.max(old.opened);
}

/// The next look asks the keyring again at once.
static TRY_NOW: AtomicBool = AtomicBool::new(false);

/// The saved list can't be opened now: [list] has only what was opened meanwhile.
pub fn locked() -> bool {
    store(|s| s.locked)
}

/// (Called by sealed.rs.) The keyring answered after all: the saved list is back.
#[cfg_attr(test, allow(dead_code))]
pub fn opened() {
    if CACHE.lock().unwrap().as_ref().is_some_and(|s| s.locked) {
        TRY_NOW.store(true, Ordering::SeqCst);
        locked();
    }
    // (Or somebody else read it a moment ago.)
    if JOINED.swap(false, Ordering::SeqCst) {
        crate::events::emit(crate::events::Event::Recents);
    }
}

/// Most recently opened first.
pub fn list() -> Vec<Recent> {
    with(|l| {
        let mut v = l.clone();
        v.sort_by(|a, b| b.opened.cmp(&a.opened));
        v
    })
}

pub fn get(uri: &str) -> Option<Recent> {
    with(|l| l.iter().find(|r| r.uri == uri).cloned())
}

/// The [MAX] opened last stay.
fn trim(l: &mut Vec<Recent>) {
    if l.len() > MAX {
        l.sort_by(|a, b| b.opened.cmp(&a.opened));
        for gone in l.drain(MAX..) {
            let _ = std::fs::remove_file(thumb_path(&gone.uri));
        }
    }
}

/// Changes (or adds) the entry for [uri]. Does nothing while recents are off.
pub fn update(uri: &str, f: impl FnOnce(&mut Recent)) {
    if CLOSED.load(Ordering::SeqCst) || !crate::data::settings::load().remember_recents {
        return;
    }
    change(|l| {
        let i = match l.iter().position(|r| r.uri == uri) {
            Some(i) => i,
            None => {
                l.push(Recent { uri: uri.to_string(), ..Recent::default() });
                l.len() - 1
            }
        };
        f(&mut l[i]);
        l[i].uri = uri.to_string();
        trim(l);
    });
}

pub fn remove(uri: &str) {
    change(|l| l.retain(|r| r.uri != uri));
    let _ = std::fs::remove_file(thumb_path(uri));
}

/// Forgets every recent document, place, bookmark and thumbnail.
pub fn clear_all() {
    store(|s| {
        s.list.clear();
        s.locked = false;
        sealed::delete(&path());
    });
    if let Ok(rd) = std::fs::read_dir(paths::thumbs_dir()) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// "Forgot PIN?" is erasing: a document that closes now leaves nothing behind.
static CLOSED: AtomicBool = AtomicBool::new(false);

/// [clear_all] for "Forgot PIN?", with the copies of documents from other apps. False when something is
/// still there. Nothing is remembered until [open_again].
pub fn erase() -> bool {
    CLOSED.store(true, Ordering::SeqCst);
    clear_all();
    paths::clear_open_dir();
    let gone = |d: PathBuf, all: bool| std::fs::read_dir(d).map(|rd| !rd.flatten().any(|e| all || e.file_name().to_string_lossy().starts_with("recents.json"))).unwrap_or(true);
    let ok = gone(paths::files_dir(), false) && gone(paths::thumbs_dir(), true) && gone(paths::open_dir(), true);
    if !ok {
        CLOSED.store(false, Ordering::SeqCst);
    }
    ok
}

pub fn open_again() {
    CLOSED.store(false, Ordering::SeqCst);
}

/// The first page's picture for [uri].
pub fn thumb_path(uri: &str) -> PathBuf {
    let h = sha2::Sha256::digest(uri.as_bytes());
    let name: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    paths::thumbs_dir().join(format!("{name}.png"))
}

/// Stores the first page's picture for [uri] (PNG bytes), sealed like the list.
pub fn save_thumb(uri: &str, png: &[u8]) -> bool {
    !CLOSED.load(Ordering::SeqCst) && sealed::write(&thumb_path(uri), png).is_ok()
}

/// The first page's picture for [uri] (PNG bytes). One from before encryption is sealed on the way.
pub fn load_thumb(uri: &str) -> Option<Vec<u8>> {
    sealed::read_picture(&thumb_path(uri))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_halves_of_a_document_make_one() {
        let mark = |page, title: &str| Bookmark { page, title: title.into(), created: 0 };
        let old = Recent { uri: "u".into(), page: 40, fit: "page".into(), zoom: 2.0, bookmarks: vec![mark(3, "a"), mark(8, "b")], opened: 1, ..Recent::default() };
        // The same page marked again: once, with its new name. Read on and zoomed by hand: that counts.
        let mut m = Recent { uri: "u".into(), page: 12, fit: "width".into(), zoom: 1.25, bookmarks: vec![mark(8, "new")], opened: 2, ..Recent::default() };
        joined(&mut m, old.clone());
        assert_eq!((m.page, m.fit.as_str(), m.zoom, m.opened), (12, "width", 1.25, 2));
        assert_eq!(m.bookmarks, [mark(3, "a"), mark(8, "new")]);
        // Not longer than before.
        let mut l: Vec<Recent> = (0..MAX as i64 + 5).map(|i| Recent { uri: format!("test:{i}"), opened: i, ..Recent::default() }).collect();
        trim(&mut l);
        assert_eq!((l.len(), l[0].opened, l[MAX - 1].opened), (MAX, MAX as i64 + 4, 5));
    }

    #[test]
    fn update_and_order() {
        let d = std::env::temp_dir().join(format!("docctrl-recents-{}", std::process::id()));
        unsafe { std::env::set_var("DOCCTRL_DATA", &d) };
        update("file:///a.pdf", |r| {
            r.opened = 1;
            r.page = 4;
        });
        update("file:///b.pdf", |r| r.opened = 2);
        assert_eq!(list()[0].uri, "file:///b.pdf");
        assert_eq!(get("file:///a.pdf").unwrap().page, 4);
        remove("file:///b.pdf");
        assert_eq!(list().len(), 1);
        // On disk it's sealed: no document names in the file.
        let disk = std::fs::read(path()).unwrap();
        assert!(sealed::is_sealed(&disk));
        assert!(!disk.windows(5).any(|w| w == b"a.pdf"));
        let sealed::Read::Data(plain) = sealed::read(&path()) else { panic!("recents don't open") };
        let back: Vec<Recent> = serde_json::from_slice(&plain).unwrap();
        assert_eq!(back[0].page, 4);
        // The first page's picture too.
        assert!(save_thumb("file:///a.pdf", b"\x89PNG picture"));
        assert!(sealed::is_sealed(&std::fs::read(thumb_path("file:///a.pdf")).unwrap()));
        assert_eq!(load_thumb("file:///a.pdf").as_deref(), Some(&b"\x89PNG picture"[..]));

        // A list and a picture from before encryption are read, and sealed in place.
        *CACHE.lock().unwrap() = None;
        std::fs::write(path(), br#"[{"uri":"file:///old.pdf","name":"old.pdf","page":7,"fit":"page","zoom":1.5,"rotation":1,"scroll":"single","colours":"sepia","opened":5,"bookmarks":[{"page":2,"title":"Here","created":1}]}]"#).unwrap();
        std::fs::write(thumb_path("file:///old.pdf"), b"\x89PNG old").unwrap();
        let old = get("file:///old.pdf").unwrap();
        assert_eq!((old.page, old.bookmarks.len()), (7, 1));
        assert!(sealed::is_sealed(&std::fs::read(path()).unwrap()));
        assert_eq!(load_thumb("file:///old.pdf").as_deref(), Some(&b"\x89PNG old"[..]));
        assert!(sealed::is_sealed(&std::fs::read(thumb_path("file:///old.pdf")).unwrap()));

        // While the keyring can't be reached the sealed list stays as it is; what's opened
        // meanwhile is kept in memory and joins the list once it opens again.
        *CACHE.lock().unwrap() = None;
        let before = std::fs::read(path()).unwrap();
        sealed::TEST_KEY.with(|k| k.set(None));
        assert!(list().is_empty());
        update("file:///new.pdf", |r| r.opened = 9);
        // A known one is opened too, and gets a bookmark: the ones it had, and its place, are not lost.
        update("file:///old.pdf", |r| {
            r.opened = 6;
            r.bookmarks.push(Bookmark { page: 9, title: "Later".into(), created: 2 });
            r.colours = Some("night".into());
        });
        assert_eq!(std::fs::read(path()).unwrap(), before);
        sealed::TEST_KEY.with(|k| k.set(Some([7; 32])));
        CACHE.lock().unwrap().as_mut().unwrap().tried -= std::time::Duration::from_secs(60);
        let names: Vec<String> = list().into_iter().map(|r| r.uri).collect();
        assert_eq!(names, ["file:///new.pdf", "file:///old.pdf"]);
        let old = get("file:///old.pdf").unwrap();
        assert_eq!((old.page, old.opened, old.name.as_str()), (7, 6, "old.pdf"));
        assert_eq!((old.fit.as_str(), old.zoom, old.rotation, old.scroll.as_deref(), old.colours.as_deref()), ("page", 1.5, 1, Some("single"), Some("night")));
        assert_eq!(old.bookmarks.iter().map(|b| (b.page, b.title.as_str())).collect::<Vec<_>>(), [(2, "Here"), (9, "Later")]);
        update("file:///new.pdf", |r| r.page = 1);
        let sealed::Read::Data(plain) = sealed::read(&path()) else { panic!("recents don't open") };
        assert_eq!(serde_json::from_slice::<Vec<Recent>>(&plain).unwrap().len(), 2);

        // One entry that can't be read costs only itself; the file as it was is kept until "Clear".
        *CACHE.lock().unwrap() = None;
        sealed::write(&path(), br#"[{"uri":"file:///good.pdf","page":3,"opened":4},7,{"uri":"file:///half.pdf","page":"?","opened":2}]"#).unwrap();
        let broken = std::fs::read(path()).unwrap();
        assert_eq!(list().iter().map(|r| (r.uri.as_str(), r.page)).collect::<Vec<_>>(), [("file:///good.pdf", 3), ("file:///half.pdf", 0)]);
        remove("file:///good.pdf");
        remove("file:///half.pdf");
        let kept = || std::fs::read_dir(paths::files_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("recents.json.unreadable-")).map(|e| std::fs::read(e.path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(kept(), [broken]);

        clear_all();
        assert!(list().is_empty());
        assert!(!path().exists());
        assert!(kept().is_empty());
        std::fs::remove_dir_all(&d).ok();
    }
}
