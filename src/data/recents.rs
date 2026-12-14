// SPDX-License-Identifier: GPL-3.0-only
//! Recent documents, each with the page you were on, its zoom, rotation and your bookmarks, in
//! ~/.local/share/docctrl/recents.json, and a small picture of its first page in the cache. Nothing
//! is written while "Remember recent documents" is off.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::data::paths;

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

static CACHE: Mutex<Option<Vec<Recent>>> = Mutex::new(None);

fn path() -> PathBuf {
    paths::files_dir().join("recents.json")
}

fn with<T>(f: impl FnOnce(&mut Vec<Recent>) -> T) -> T {
    let mut c = CACHE.lock().unwrap();
    if c.is_none() {
        *c = Some(std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    }
    f(c.as_mut().unwrap())
}

fn save(list: &[Recent]) {
    let _ = paths::write_atomic(&path(), &serde_json::to_vec(list).unwrap_or_default());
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

/// Changes (or adds) the entry for [uri]. Does nothing while recents are off.
pub fn update(uri: &str, f: impl FnOnce(&mut Recent)) {
    if !crate::data::settings::load().remember_recents {
        return;
    }
    with(|l| {
        let i = match l.iter().position(|r| r.uri == uri) {
            Some(i) => i,
            None => {
                l.push(Recent { uri: uri.to_string(), ..Recent::default() });
                l.len() - 1
            }
        };
        f(&mut l[i]);
        l[i].uri = uri.to_string();
        if l.len() > MAX {
            l.sort_by(|a, b| b.opened.cmp(&a.opened));
            for gone in l.drain(MAX..) {
                let _ = std::fs::remove_file(thumb_path(&gone.uri));
            }
        }
        save(l);
    });
}

pub fn remove(uri: &str) {
    with(|l| {
        l.retain(|r| r.uri != uri);
        save(l);
    });
    let _ = std::fs::remove_file(thumb_path(uri));
}

/// Forgets every recent document, place, bookmark and thumbnail.
pub fn clear_all() {
    with(|l| {
        l.clear();
        save(l);
    });
    if let Ok(rd) = std::fs::read_dir(paths::thumbs_dir()) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The first page's picture for [uri].
pub fn thumb_path(uri: &str) -> PathBuf {
    let h = sha2::Sha256::digest(uri.as_bytes());
    let name: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    paths::thumbs_dir().join(format!("{name}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let back: Vec<Recent> = serde_json::from_slice(&std::fs::read(path()).unwrap()).unwrap();
        assert_eq!(back[0].page, 4);
        clear_all();
        assert!(list().is_empty());
        std::fs::remove_dir_all(&d).ok();
    }
}
