// SPDX-License-Identifier: GPL-3.0-only
//! The drawn pages on the main thread: a cache of page pictures and tiles (as GPU textures),
//! kept within a memory budget (least recently drawn go first), and what to ask the render
//! workers for next. The page view and the page grid share it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::{gdk, glib};

use crate::doc::pool::{Control, Done, JobKey, Pool};

/// Memory for drawn tiles and page pictures.
const BUDGET: usize = 96 * 1024 * 1024;

/// Who asks: the page view first, then the page grid, then everything else.
pub const VIEW: usize = 0;
pub const GRID: usize = 1;
pub const OTHER: usize = 2;

struct Entry {
    tex: gdk::Texture,
    bytes: usize,
    used: u64,
}

pub struct Render {
    pool: Pool,
    pub sizes: Rc<Vec<(f64, f64)>>,
    cache: RefCell<HashMap<JobKey, Entry>>,
    bytes: Cell<usize>,
    tick: Cell<u64>,
    wanted: RefCell<[Vec<JobKey>; 3]>,
    listeners: RefCell<Vec<(u64, Rc<dyn Fn(JobKey)>)>>,
    next_id: Cell<u64>,
}

impl Render {
    pub fn new(pool: Pool, rx: async_channel::Receiver<Done>, sizes: Vec<(f64, f64)>) -> Rc<Render> {
        let r = Rc::new(Render { pool, sizes: Rc::new(sizes), cache: RefCell::new(HashMap::new()), bytes: Cell::new(0), tick: Cell::new(1), wanted: RefCell::new([vec![], vec![], vec![]]), listeners: RefCell::new(vec![]), next_id: Cell::new(1) });
        let weak: Weak<Render> = Rc::downgrade(&r);
        glib::spawn_future_local(async move {
            while let Ok(d) = rx.recv().await {
                let Some(r) = weak.upgrade() else { break };
                r.arrived(d);
            }
        });
        r
    }

    fn arrived(&self, d: Done) {
        let Some(px) = d.pixels else { return };
        if d.epoch != self.pool.epoch() {
            return;
        }
        let bytes = px.data.len();
        let tex: gdk::Texture = gdk::MemoryTexture::new(px.width, px.height, gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(px.data), px.stride).into();
        let t = self.tick.get();
        if let Some(old) = self.cache.borrow_mut().insert(d.key, Entry { tex, bytes, used: t }) {
            self.bytes.set(self.bytes.get() - old.bytes);
        }
        self.bytes.set(self.bytes.get() + bytes);
        self.evict();
        // Drop it from the lists, so it isn't asked for again.
        for l in self.wanted.borrow_mut().iter_mut() {
            l.retain(|k| *k != d.key);
        }
        let ls: Vec<Rc<dyn Fn(JobKey)>> = self.listeners.borrow().iter().map(|(_, f)| f.clone()).collect();
        for f in ls {
            f(d.key);
        }
    }

    fn evict(&self) {
        if self.bytes.get() <= BUDGET {
            return;
        }
        let now = self.tick.get();
        let mut c = self.cache.borrow_mut();
        let mut order: Vec<(u64, JobKey)> = c.iter().filter(|(_, e)| e.used + 1 < now).map(|(k, e)| (e.used, *k)).collect();
        order.sort_by_key(|(u, _)| *u);
        let target = BUDGET * 85 / 100;
        for (_, k) in order {
            if self.bytes.get() <= target {
                break;
            }
            if let Some(e) = c.remove(&k) {
                self.bytes.set(self.bytes.get() - e.bytes);
            }
        }
    }

    /// A new frame: what's drawn from now on counts as recently used.
    pub fn frame(&self) {
        self.tick.set(self.tick.get() + 1);
    }

    /// The texture for [key] if drawn (and marks it as used).
    pub fn get(&self, key: &JobKey) -> Option<gdk::Texture> {
        let t = self.tick.get();
        self.cache.borrow_mut().get_mut(key).map(|e| {
            e.used = t;
            e.tex.clone()
        })
    }

    pub fn has(&self, key: &JobKey) -> bool {
        self.cache.borrow().contains_key(key)
    }

    /// Tiles of [page] at another scale than [scale] that are in the cache (to show while the
    /// right ones are drawn).
    pub fn other_tiles(&self, page: u32, rot: u8, scale: u32) -> Vec<(JobKey, gdk::Texture)> {
        self.cache
            .borrow()
            .iter()
            .filter(|(k, _)| matches!(k, JobKey::Tile { page: p, rot: r, scale: s, .. } if *p == page && *r == rot && *s != scale))
            .map(|(k, e)| (*k, e.tex.clone()))
            .collect()
    }

    /// What [who] wants drawn now, most wanted first (replaces its earlier list).
    pub fn want(&self, who: usize, jobs: Vec<JobKey>) {
        let jobs: Vec<JobKey> = {
            let c = self.cache.borrow();
            jobs.into_iter().filter(|k| !c.contains_key(k)).collect()
        };
        let all = {
            let mut w = self.wanted.borrow_mut();
            w[who] = jobs;
            w.iter().flatten().copied().collect::<Vec<_>>()
        };
        self.pool.set_wanted(all);
    }

    pub fn listen(&self, f: impl Fn(JobKey) + 'static) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        self.listeners.borrow_mut().push((id, Rc::new(f)));
        id
    }

    pub fn unlisten(&self, id: u64) {
        self.listeners.borrow_mut().retain(|(i, _)| *i != id);
    }

    /// Sends a change to every copy of the document; everything drawn before is dropped.
    pub fn control(&self, c: Control) {
        self.pool.control(c);
        self.cache.borrow_mut().clear();
        self.bytes.set(0);
        for l in self.wanted.borrow_mut().iter_mut() {
            l.clear();
        }
        let ls: Vec<Rc<dyn Fn(JobKey)>> = self.listeners.borrow().iter().map(|(_, f)| f.clone()).collect();
        for f in ls {
            f(JobKey::Preview { page: u32::MAX, rot: 0 });
        }
    }
}
