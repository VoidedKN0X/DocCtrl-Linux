// SPDX-License-Identifier: GPL-3.0-only
//! The render workers: a few threads, each with its own copy of the open document (poppler
//! documents must not be used by two threads at once), taking jobs from one shared list.
//!
//! The screen says what it wants (the pages and tiles in view first, then what's next to them)
//! and replaces the whole list whenever that changes, so a fast scroll through 500 pages never
//! leaves a queue of pages nobody looks at any more. Results go back to the main loop.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

/// Tiles are this many device pixels square: a zoomed-in page is drawn in pieces, only the ones
/// in view, so memory stays the same at any zoom.
pub const TILE: i32 = 512;
/// Small whole-page pictures: what shows while tiles are drawn, the page grid and thumbnails.
pub const PREVIEW_W: i32 = 240;
/// Tile scales are device pixels per point times this.
pub const SCALE_UNIT: f64 = 1000.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum JobKey {
    Preview { page: u32, rot: u8 },
    Tile { page: u32, scale: u32, rot: u8, tx: u16, ty: u16 },
}

impl JobKey {
    pub fn page(&self) -> usize {
        match self {
            JobKey::Preview { page, .. } | JobKey::Tile { page, .. } => *page as usize,
        }
    }
}

/// Drawn pixels: cairo's ARGB32 (BGRA in memory on the phone), premultiplied.
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub data: Vec<u8>,
}

pub struct Done {
    pub key: JobKey,
    pub epoch: u32,
    pub pixels: Option<Pixels>,
}

/// A change every copy of the document makes (filled-in form fields).
#[derive(Clone, Debug)]
pub enum Control {
    Form(crate::doc::pdf::FormChange),
}

pub trait Backend: Send {
    fn render(&mut self, key: JobKey) -> Option<Pixels>;
    fn control(&mut self, _c: &Control) {}
}

struct Queue {
    wanted: Vec<JobKey>,
    inflight: HashSet<JobKey>,
    controls: Vec<Vec<Control>>,
    epoch: u32,
    quit: bool,
}

pub struct Pool {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Pool {
    pub fn new(backends: Vec<Box<dyn Backend>>) -> (Pool, async_channel::Receiver<Done>) {
        let (tx, rx) = async_channel::unbounded();
        let shared = Arc::new((Mutex::new(Queue { wanted: vec![], inflight: HashSet::new(), controls: vec![vec![]; backends.len()], epoch: 0, quit: false }), Condvar::new()));
        for (me, mut b) in backends.into_iter().enumerate() {
            let (shared, tx) = (shared.clone(), tx.clone());
            std::thread::Builder::new()
                .name(format!("docctrl-render-{me}"))
                .spawn(move || {
                    loop {
                        let (job, controls, epoch) = {
                            let (lock, cv) = &*shared;
                            let mut q = lock.lock().unwrap();
                            loop {
                                if q.quit {
                                    return;
                                }
                                if !q.controls[me].is_empty() {
                                    break (None, std::mem::take(&mut q.controls[me]), q.epoch);
                                }
                                if !q.wanted.is_empty() {
                                    let j = q.wanted.remove(0);
                                    q.inflight.insert(j);
                                    break (Some(j), vec![], q.epoch);
                                }
                                q = cv.wait(q).unwrap();
                            }
                        };
                        for c in &controls {
                            b.control(c);
                        }
                        if let Some(key) = job {
                            let pixels = b.render(key);
                            shared.0.lock().unwrap().inflight.remove(&key);
                            if tx.send_blocking(Done { key, epoch, pixels }).is_err() {
                                return;
                            }
                        }
                    }
                })
                .expect("render thread");
        }
        (Pool { shared }, rx)
    }

    /// What to draw, most wanted first; replaces the earlier list. Jobs being drawn now stay.
    pub fn set_wanted(&self, jobs: Vec<JobKey>) {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap();
        let mut seen = HashSet::new();
        let inflight = q.inflight.clone();
        q.wanted = jobs.into_iter().filter(|j| !inflight.contains(j) && seen.insert(*j)).collect();
        cv.notify_all();
    }

    /// Sends [c] to every copy of the document; pictures drawn before it are dropped (a new epoch).
    pub fn control(&self, c: Control) -> u32 {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap();
        for l in q.controls.iter_mut() {
            l.push(c.clone());
        }
        q.epoch += 1;
        cv.notify_all();
        q.epoch
    }

    pub fn epoch(&self) -> u32 {
        self.shared.0.lock().unwrap().epoch
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap();
        q.quit = true;
        q.wanted.clear();
        cv.notify_all();
    }
}

/// Where tile [tx],[ty] of a page [w]×[h] device pixels big starts, and its size.
pub fn tile_rect(w: i32, h: i32, tx: u16, ty: u16) -> (i32, i32, i32, i32) {
    let (x0, y0) = (tx as i32 * TILE, ty as i32 * TILE);
    (x0, y0, (w - x0).clamp(0, TILE), (h - y0).clamp(0, TILE))
}

/// A page's size in points once turned by [rot] quarter turns.
pub fn turned(size: (f64, f64), rot: u8) -> (f64, f64) {
    if rot % 2 == 1 { (size.1, size.0) } else { size }
}

/// The device pixel size of a page at [scale] device pixels per point.
pub fn device_size(size: (f64, f64), rot: u8, scale: f64) -> (i32, i32) {
    let (w, h) = turned(size, rot);
    (((w * scale).ceil() as i32).max(1), ((h * scale).ceil() as i32).max(1))
}

/// The scale and the part of the page (x, y, width, height in device pixels) a job draws.
pub fn job_area(key: JobKey, size: (f64, f64)) -> (f64, i32, i32, i32, i32) {
    match key {
        JobKey::Preview { rot, .. } => {
            let (w, _) = turned(size, rot);
            let scale = PREVIEW_W as f64 / w.max(1.0);
            let (dw, dh) = device_size(size, rot, scale);
            (scale, 0, 0, dw, dh.min(PREVIEW_W * 8))
        }
        JobKey::Tile { scale, rot, tx, ty, .. } => {
            let s = scale as f64 / SCALE_UNIT;
            let (dw, dh) = device_size(size, rot, s);
            let (x, y, w, h) = tile_rect(dw, dh, tx, ty);
            (s, x, y, w, h)
        }
    }
}

/// Sets up [cr] so drawing the page (in its own points) lands turned by [rot] quarter turns, at
/// [scale], with device pixel ([x0], [y0]) at the surface's corner.
pub fn page_transform(cr: &gtk::cairo::Context, size: (f64, f64), rot: u8, scale: f64, x0: i32, y0: i32) {
    let (w, h) = size;
    cr.translate(-x0 as f64, -y0 as f64);
    match rot % 4 {
        1 => {
            cr.translate(h * scale, 0.0);
            cr.rotate(std::f64::consts::FRAC_PI_2);
        }
        2 => {
            cr.translate(w * scale, h * scale);
            cr.rotate(std::f64::consts::PI);
        }
        3 => {
            cr.translate(0.0, w * scale);
            cr.rotate(3.0 * std::f64::consts::FRAC_PI_2);
        }
        _ => {}
    }
    cr.scale(scale, scale);
}

/// Draws a job with [draw] (which paints the page in its own points) on white paper.
pub fn draw_job(key: JobKey, size: (f64, f64), draw: impl FnOnce(&gtk::cairo::Context)) -> Option<Pixels> {
    let (scale, x0, y0, w, h) = job_area(key, size);
    if w <= 0 || h <= 0 {
        return None;
    }
    let rot = match key {
        JobKey::Preview { rot, .. } | JobKey::Tile { rot, .. } => rot,
    };
    let mut surf = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = gtk::cairo::Context::new(&surf).ok()?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok()?;
        page_transform(&cr, size, rot, scale, x0, y0);
        draw(&cr);
    }
    surf.flush();
    let stride = surf.stride() as usize;
    let data = surf.data().ok()?.to_vec();
    Some(Pixels { width: w, height: h, stride, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_page() {
        let (w, h) = device_size((612.0, 792.0), 0, 2.0);
        assert_eq!((w, h), (1224, 1584));
        assert_eq!(tile_rect(w, h, 2, 3), (1024, 1536, 200, 48));
        assert_eq!(device_size((612.0, 792.0), 1, 1.0), (792, 612));
    }

    #[test]
    fn rotation_maps_corners() {
        let mut s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 10, 10).unwrap();
        let _ = &mut s;
        let cr = gtk::cairo::Context::new(&s).unwrap();
        // A 100x200 page turned once: its top left corner goes to the top right.
        page_transform(&cr, (100.0, 200.0), 1, 1.0, 0, 0);
        let (x, y) = cr.user_to_device(0.0, 0.0);
        assert_eq!((x.round(), y.round()), (200.0, 0.0));
        let (x, y) = cr.user_to_device(100.0, 200.0);
        assert_eq!((x.round(), y.round()), (0.0, 100.0));
    }

    struct Fake;
    impl Backend for Fake {
        fn render(&mut self, key: JobKey) -> Option<Pixels> {
            Some(Pixels { width: 1, height: 1, stride: 4, data: vec![key.page() as u8; 4] })
        }
    }

    #[test]
    fn workers_render_what_is_wanted() {
        let (pool, rx) = Pool::new(vec![Box::new(Fake), Box::new(Fake)]);
        pool.set_wanted((0..10).map(|p| JobKey::Preview { page: p, rot: 0 }).collect());
        let mut got: Vec<usize> = (0..10).map(|_| rx.recv_blocking().unwrap().key.page()).collect();
        got.sort();
        assert_eq!(got, (0..10).collect::<Vec<_>>());
    }
}
