// SPDX-License-Identifier: GPL-3.0-only
//! The page view: the pages one under the other (or one at a time), drawn by the render workers
//! as small whole-page pictures first and sharp tiles after, only for what's in view.
//!
//! It is a scrollable widget inside a GtkScrolledWindow, which gives touch scrolling with momentum
//! and scroll bars; the view itself only lays out the pages for the current width, zoom and
//! rotation, and draws them. Pinch to zoom around your fingers, double-tap to zoom in and out,
//! Ctrl + scroll with a mouse. While zooming, the tiles already drawn are stretched and the right
//! ones are asked for once your fingers stop.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use crate::doc::Rect;
use crate::doc::pool::{self, JobKey, PREVIEW_W, SCALE_UNIT, TILE};
use crate::ui::render::{self, Render};

const MARGIN: f64 = 8.0;
const GAP: f64 = 12.0;
pub const MIN_ZOOM: f64 = 0.4;
pub const MAX_ZOOM: f64 = 10.0;
/// Never draw finer than this many device pixels per point (about 860 dpi).
const MAX_DEVICE_SCALE: f64 = 12.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    Width,
    Page,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Colours {
    Normal,
    Night,
    Sepia,
}

/// What's drawn over the pages.
#[derive(Default, Clone)]
pub struct Marks {
    /// Search matches per page.
    pub hits: HashMap<usize, Vec<Rect>>,
    /// The match you're on.
    pub current: Option<(usize, Rect)>,
    /// Selected text: its page and rectangles, and where the two handles are.
    pub selection: Option<(usize, Vec<Rect>)>,
    pub handles: Option<(usize, (f64, f64), (f64, f64))>,
    /// Form fields you can fill in, lightly tinted.
    pub fields: HashMap<usize, Vec<Rect>>,
}

pub struct St {
    render: Option<Rc<Render>>,
    sizes: Rc<Vec<(f64, f64)>>,
    pub rot: u8,
    pub fit: Fit,
    /// Relative to the fit.
    pub zoom: f64,
    pub single: bool,
    /// The page shown in single page mode.
    pub current: usize,
    pub colours: Colours,
    pub marks: Marks,
    // Layout
    scale: f64,
    tops: Vec<f64>,
    single_top: f64,
    content_w: f64,
    content_h: f64,
    vw: f64,
    vh: f64,
    /// Device scale key the tiles are asked for at (changes when zooming stops).
    settled: u32,
    zooming: bool,
    pending_goto: Option<(usize, Option<f64>, Option<f64>)>,
    last_page: usize,
    wanted_queued: bool,
    /// Pointer position (for Ctrl + scroll).
    pointer: (f64, f64),
    wheel_at: i64,
    listener: Option<u64>,
}

impl Default for St {
    fn default() -> Self {
        St {
            render: None,
            sizes: Rc::new(vec![]),
            rot: 0,
            fit: Fit::Width,
            zoom: 1.0,
            single: false,
            current: 0,
            colours: Colours::Normal,
            marks: Marks::default(),
            scale: 1.0,
            tops: vec![],
            single_top: MARGIN,
            content_w: 1.0,
            content_h: 1.0,
            vw: 0.0,
            vh: 0.0,
            settled: 0,
            zooming: false,
            pending_goto: None,
            last_page: usize::MAX,
            wanted_queued: false,
            pointer: (0.0, 0.0),
            wheel_at: 0,
            listener: None,
        }
    }
}

type Cb<T> = RefCell<Option<Rc<T>>>;

#[derive(Default)]
pub struct Callbacks {
    pub page: Cb<dyn Fn(usize)>,
    pub tap: Cb<dyn Fn(f64, f64)>,
    /// Long press at a point: true when it started selecting.
    pub long_press: Cb<dyn Fn(f64, f64) -> bool>,
    /// A drag starting at a point (mouse: [true]): true to take it (selecting text).
    pub drag_begin: Cb<dyn Fn(f64, f64, bool) -> bool>,
    pub drag_update: Cb<dyn Fn(f64, f64)>,
    /// The end of it (true: it was only a click).
    pub drag_end: Cb<dyn Fn(bool)>,
    pub zoomed: Cb<dyn Fn()>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct DocView {
        pub hadj: RefCell<Option<gtk::Adjustment>>,
        pub vadj: RefCell<Option<gtk::Adjustment>>,
        /// Natural (true) or minimum scroll policy, horizontally and vertically.
        pub hpol: Cell<bool>,
        pub vpol: Cell<bool>,
        pub handlers: RefCell<Vec<(gtk::Adjustment, glib::SignalHandlerId)>>,
        pub st: RefCell<St>,
        pub cb: Callbacks,
        pub tap_timer: RefCell<Option<glib::SourceId>>,
        pub selecting: Cell<bool>,
        pub drag_start: Cell<(f64, f64)>,
        /// Where the last press was, and whether it selected text: then its release is no tap.
        pub press: Cell<(f64, f64)>,
        pub held: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DocView {
        const NAME: &'static str = "DocCtrlDocView";
        type Type = super::DocView;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
    }

    impl ObjectImpl for DocView {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                vec![
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hscroll-policy"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vscroll-policy"),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "hadjustment" => self.obj().set_adj(value.get::<Option<gtk::Adjustment>>().ok().flatten(), true),
                "vadjustment" => self.obj().set_adj(value.get::<Option<gtk::Adjustment>>().ok().flatten(), false),
                "hscroll-policy" => self.hpol.set(value.get::<gtk::ScrollablePolicy>().is_ok_and(|p| p == gtk::ScrollablePolicy::Natural)),
                "vscroll-policy" => self.vpol.set(value.get::<gtk::ScrollablePolicy>().is_ok_and(|p| p == gtk::ScrollablePolicy::Natural)),
                _ => {}
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "hadjustment" => self.hadj.borrow().to_value(),
                "vadjustment" => self.vadj.borrow().to_value(),
                "hscroll-policy" => (if self.hpol.get() { gtk::ScrollablePolicy::Natural } else { gtk::ScrollablePolicy::Minimum }).to_value(),
                _ => (if self.vpol.get() { gtk::ScrollablePolicy::Natural } else { gtk::ScrollablePolicy::Minimum }).to_value(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_focusable(true);
            obj.add_css_class("docview");
            obj.gestures();
        }

        fn dispose(&self) {
            let id = self.st.borrow_mut().listener.take();
            if let (Some(id), Some(r)) = (id, self.st.borrow().render.clone()) {
                r.unlisten(id);
            }
            for (a, h) in self.handlers.borrow_mut().drain(..) {
                super::disconnect_adj(&a, h);
            }
        }
    }

    impl WidgetImpl for DocView {
        fn measure(&self, _o: gtk::Orientation, _for: i32) -> (i32, i32, i32, i32) {
            (50, 300, -1, -1)
        }

        fn size_allocate(&self, w: i32, h: i32, _b: i32) {
            self.obj().allocated(w as f64, h as f64);
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().draw(s);
        }
    }

    impl ScrollableImpl for DocView {}
}

glib::wrapper! {
    pub struct DocView(ObjectSubclass<imp::DocView>) @extends gtk::Widget, @implements gtk::Scrollable, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for DocView {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// A page's point (x, y as the page is shown unturned) once the page is turned [rot] times.
pub fn rotp(size: (f64, f64), rot: u8, x: f64, y: f64) -> (f64, f64) {
    let (w, h) = size;
    match rot % 4 {
        1 => (h - y, x),
        2 => (w - x, h - y),
        3 => (y, w - x),
        _ => (x, y),
    }
}

/// The other way round.
pub fn unrotp(size: (f64, f64), rot: u8, rx: f64, ry: f64) -> (f64, f64) {
    let (w, h) = size;
    match rot % 4 {
        1 => (ry, h - rx),
        2 => (w - rx, h - ry),
        3 => (w - ry, rx),
        _ => (rx, ry),
    }
}

/// Colour matrices for night and sepia pages: rows are the output's red, green, blue.
fn matrix(rows: [[f32; 3]; 3]) -> graphene::Matrix {
    let mut m = [0f32; 16];
    for (out, row) in rows.iter().enumerate() {
        for (inp, v) in row.iter().enumerate() {
            m[inp * 4 + out] = *v;
        }
    }
    m[15] = 1.0;
    graphene::Matrix::from_float(m)
}

fn colour_matrix(c: Colours) -> Option<(graphene::Matrix, graphene::Vec4)> {
    match c {
        Colours::Normal => None,
        // Inverted with the hues kept (red stays red), not quite black and white, for the night.
        Colours::Night => {
            let h = [[-0.574f32, 1.43, 0.144], [0.426, 0.43, 0.144], [0.426, 1.43, -0.856]];
            let rows = h.map(|r| r.map(|v| -0.88 * v));
            Some((matrix(rows), graphene::Vec4::new(0.94, 0.94, 0.94, 0.0)))
        }
        // Dark brown ink on warm paper.
        Colours::Sepia => {
            let (ink, paper) = ([0.20f32, 0.15, 0.10], [0.98f32, 0.94, 0.84]);
            let rows = [[paper[0] - ink[0], 0.0, 0.0], [0.0, paper[1] - ink[1], 0.0], [0.0, 0.0, paper[2] - ink[2]]];
            Some((matrix(rows), graphene::Vec4::new(ink[0], ink[1], ink[2], 0.0)))
        }
    }
}

impl DocView {
    pub fn new() -> DocView {
        DocView::default()
    }

    fn st(&self) -> std::cell::RefMut<'_, St> {
        self.imp().st.borrow_mut()
    }

    pub fn state(&self) -> std::cell::Ref<'_, St> {
        self.imp().st.borrow()
    }

    pub fn callbacks(&self) -> &Callbacks {
        &self.imp().cb
    }

    fn set_adj(&self, adj: Option<gtk::Adjustment>, horizontal: bool) {
        let imp = self.imp();
        let slot = if horizontal { &imp.hadj } else { &imp.vadj };
        if let Some(old) = slot.borrow().as_ref() {
            let mut hs = imp.handlers.borrow_mut();
            if let Some(i) = hs.iter().position(|(a, _)| a == old) {
                let (a, h) = hs.remove(i);
                disconnect_adj(&a, h);
            }
        }
        if let Some(a) = &adj {
            let weak = self.downgrade();
            let h = a.connect_value_changed(move |_| {
                if let Some(v) = weak.upgrade() {
                    v.scrolled();
                }
            });
            imp.handlers.borrow_mut().push((a.clone(), h));
        }
        slot.replace(adj);
        self.queue_allocate();
    }

    fn adj(&self, horizontal: bool) -> Option<gtk::Adjustment> {
        if horizontal { self.imp().hadj.borrow().clone() } else { self.imp().vadj.borrow().clone() }
    }

    fn scroll_values(&self) -> (f64, f64) {
        (self.adj(true).map(|a| a.value()).unwrap_or(0.0), self.adj(false).map(|a| a.value()).unwrap_or(0.0))
    }

    /// Shows a document: its render workers' cache and page sizes, starting at [page].
    pub fn set_doc(&self, render: Rc<Render>, page: usize, top: Option<f64>) {
        let weak = self.downgrade();
        let id = render.listen(move |k| {
            if let Some(v) = weak.upgrade() {
                // Everything dropped (a form changed): ask again.
                if k.page() == u32::MAX as usize {
                    v.want_soon();
                }
                if v.is_page_visible(k.page()) {
                    v.queue_draw();
                }
            }
        });
        {
            let mut st = self.st();
            st.sizes = render.sizes.clone();
            st.render = Some(render);
            st.listener = Some(id);
            st.current = page;
            st.pending_goto = Some((page, top, None));
        }
        self.queue_allocate();
    }

    pub fn pages(&self) -> usize {
        self.state().sizes.len()
    }


    // ---------- Layout ----------

    fn base_scale(st: &St) -> f64 {
        let n = st.sizes.len();
        if n == 0 || st.vw < 2.0 {
            return 1.0;
        }
        let turned = |i: usize| pool::turned(st.sizes[i], st.rot);
        let (mw, mh) = if st.single {
            turned(st.current.min(n - 1))
        } else {
            (0..n).map(turned).fold((1.0f64, 1.0f64), |a, s| (a.0.max(s.0), a.1.max(s.1)))
        };
        let m = if st.single { 0.0 } else { MARGIN };
        let fw = (st.vw - 2.0 * m).max(10.0) / mw;
        match st.fit {
            Fit::Width => fw,
            Fit::Page => fw.min((st.vh - 2.0 * m).max(10.0) / mh),
        }
    }

    fn compute(st: &mut St, sf: f64) {
        let n = st.sizes.len();
        let base = Self::base_scale(st);
        st.zoom = st.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let max_scale = MAX_DEVICE_SCALE / sf;
        if base * st.zoom > max_scale {
            st.zoom = max_scale / base;
        }
        st.scale = base * st.zoom;
        let turned = |i: usize| pool::turned(st.sizes[i], st.rot);
        let mut max_w: f64 = 1.0;
        if st.single {
            let (w, h) = if n > 0 { turned(st.current.min(n - 1)) } else { (1.0, 1.0) };
            let (pw, ph) = (w * st.scale, h * st.scale);
            st.content_w = st.vw.max(pw);
            st.content_h = st.vh.max(ph);
            st.single_top = ((st.vh - ph) / 2.0).max(0.0);
            st.tops.clear();
        } else {
            st.tops.clear();
            let mut y = MARGIN;
            for i in 0..n {
                let (w, h) = turned(i);
                max_w = max_w.max(w);
                st.tops.push(y);
                y += h * st.scale + GAP;
            }
            st.content_h = (y - GAP + MARGIN).max(st.vh);
            st.content_w = st.vw.max(max_w * st.scale + 2.0 * MARGIN);
        }
    }

    fn page_x(st: &St, i: usize) -> f64 {
        let w = pool::turned(st.sizes.get(i).copied().unwrap_or((1.0, 1.0)), st.rot).0 * st.scale;
        ((st.content_w - w) / 2.0).max(if st.single { 0.0 } else { MARGIN })
    }

    fn page_top(st: &St, i: usize) -> f64 {
        if st.single { st.single_top } else { st.tops.get(i).copied().unwrap_or(0.0) }
    }

    /// The page under content y.
    fn page_at(st: &St, cy: f64) -> usize {
        if st.single {
            return st.current;
        }
        st.tops.partition_point(|t| *t <= cy).saturating_sub(1).min(st.sizes.len().saturating_sub(1))
    }

    /// Widget coordinates to (page, x, y) in the page's turned points.
    pub fn to_doc(&self, wx: f64, wy: f64) -> Option<(usize, f64, f64)> {
        let (hv, vv) = self.scroll_values();
        let st = self.state();
        if st.sizes.is_empty() {
            return None;
        }
        let (cx, cy) = (wx + hv, wy + vv);
        let i = Self::page_at(&st, cy);
        Some((i, (cx - Self::page_x(&st, i)) / st.scale, (cy - Self::page_top(&st, i)) / st.scale))
    }

    /// Widget coordinates to (page, x, y) in the page's own points (unturned), when on a page.
    pub fn hit(&self, wx: f64, wy: f64) -> Option<(usize, f64, f64)> {
        let (i, rx, ry) = self.to_doc(wx, wy)?;
        let size = self.state().sizes[i];
        let (tw, th) = pool::turned(size, self.state().rot);
        if rx < -4.0 || ry < -4.0 || rx > tw + 4.0 || ry > th + 4.0 {
            return None;
        }
        let (x, y) = unrotp(size, self.state().rot, rx, ry);
        Some((i, x, y))
    }

    /// A page point (unturned points) in widget coordinates.
    pub fn to_widget(&self, page: usize, x: f64, y: f64) -> (f64, f64) {
        let (hv, vv) = self.scroll_values();
        let st = self.state();
        let size = st.sizes.get(page).copied().unwrap_or((1.0, 1.0));
        let (rx, ry) = rotp(size, st.rot, x, y);
        (Self::page_x(&st, page) + rx * st.scale - hv, Self::page_top(&st, page) + ry * st.scale - vv)
    }

    /// A page rectangle in widget coordinates.
    pub fn rect_to_widget(&self, page: usize, r: &Rect) -> graphene::Rect {
        let (ax, ay) = self.to_widget(page, r.x1, r.y1);
        let (bx, by) = self.to_widget(page, r.x2, r.y2);
        graphene::Rect::new(ax.min(bx) as f32, ay.min(by) as f32, (ax - bx).abs() as f32, (ay - by).abs() as f32)
    }

    fn allocated(&self, w: f64, h: f64) {
        let first = self.state().vw < 2.0;
        // Keep what's at the top left where it is (the phone turned, a bar appeared).
        let anchor = if first { None } else { self.to_doc(0.0, 0.0) };
        {
            let sf = self.scale_factor() as f64;
            let mut st = self.st();
            st.vw = w;
            st.vh = h;
            Self::compute(&mut st, sf);
        }
        let goto = self.st().pending_goto.take();
        if let Some((p, top, left)) = goto {
            self.place_page(p, top, left);
        } else if let Some((p, x, y)) = anchor {
            self.place(p, x, y, 0.0, 0.0);
        } else {
            self.configure(None);
        }
        if self.state().settled == 0 {
            self.settle();
        }
    }

    /// Sets the scroll bars for the current layout; [values] puts the view there.
    fn configure(&self, values: Option<(f64, f64)>) {
        let (cw, ch, vw, vh) = {
            let st = self.state();
            (st.content_w, st.content_h, st.vw, st.vh)
        };
        let (hv, vv) = values.unwrap_or_else(|| self.scroll_values());
        if let Some(a) = self.adj(true) {
            a.configure(hv.clamp(0.0, (cw - vw).max(0.0)), 0.0, cw, vw * 0.1, vw * 0.9, vw);
        }
        if let Some(a) = self.adj(false) {
            a.configure(vv.clamp(0.0, (ch - vh).max(0.0)), 0.0, ch, vh * 0.1, vh * 0.9, vh);
        }
        self.scrolled();
    }

    /// Scrolls so turned point ([rx], [ry]) of [page] is at widget point ([ax], [ay]).
    fn place(&self, page: usize, rx: f64, ry: f64, ax: f64, ay: f64) {
        let (cx, cy) = {
            let st = self.state();
            (Self::page_x(&st, page) + rx * st.scale, Self::page_top(&st, page) + ry * st.scale)
        };
        self.configure(Some((cx - ax, cy - ay)));
    }

    fn relayout(&self) {
        let sf = self.scale_factor() as f64;
        Self::compute(&mut self.st(), sf);
    }

    // ---------- Going places ----------

    /// Shows [page], with ([left], [top]) of it (unturned points) at the top left when given.
    pub fn go_to(&self, page: usize, top: Option<f64>, left: Option<f64>) {
        let n = self.pages();
        if n == 0 {
            return;
        }
        let page = page.min(n - 1);
        if self.state().vw < 2.0 {
            self.st().pending_goto = Some((page, top, left));
            self.st().current = page;
            return;
        }
        if self.state().single && self.state().current != page {
            self.st().current = page;
            self.relayout();
        }
        self.place_page(page, top, left);
    }

    /// The top left corner of a page, as a document opens.
    pub fn to_left(&self, page: usize) {
        if self.state().vw >= 2.0 && page < self.pages() {
            self.place(page, 0.0, 0.0, 8.0, MARGIN);
        }
    }

    fn place_page(&self, page: usize, top: Option<f64>, left: Option<f64>) {
        let (rot, size, single) = {
            let st = self.state();
            (st.rot, st.sizes.get(page).copied().unwrap_or((1.0, 1.0)), st.single)
        };
        let (rx, ry) = match (top, left) {
            (None, None) => (0.0, 0.0),
            (t, l) => rotp(size, rot, l.unwrap_or(0.0), t.unwrap_or(0.0)),
        };
        // A little room above the page or the point.
        let pad = if top.is_some() { 24.0 } else { MARGIN };
        if left.is_some() {
            self.place(page, rx, ry, 8.0, pad);
        } else if single {
            if top.is_some() {
                let cy = ry * self.state().scale;
                self.configure(Some((0.0, cy - pad)));
            } else {
                self.configure(Some((0.0, 0.0)));
            }
        } else {
            let hv = self.scroll_values().0;
            let cy = {
                let st = self.state();
                Self::page_top(&st, page) + ry * st.scale
            };
            self.configure(Some((hv, cy - pad)));
        }
        self.notify_page();
    }

    /// Shows a page rectangle (a search match), scrolling as little as needed.
    pub fn show_rect(&self, page: usize, r: &Rect) {
        if self.state().single && self.state().current != page {
            self.st().current = page;
            self.relayout();
            self.configure(Some((0.0, 0.0)));
        }
        let wr = self.rect_to_widget(page, r);
        let (vw, vh) = (self.state().vw, self.state().vh);
        let (hv, vv) = self.scroll_values();
        let (x, y, w, h) = (wr.x() as f64, wr.y() as f64, wr.width() as f64, wr.height() as f64);
        let nh = if x < 16.0 || x + w > vw - 16.0 { hv + x + w / 2.0 - vw / 2.0 } else { hv };
        let nv = if y < 80.0 || y + h > vh - 120.0 { vv + y + h / 2.0 - vh / 3.0 } else { vv };
        self.configure(Some((nh, nv)));
        self.notify_page();
    }

    /// The page you're reading: in view at a third of the screen's height.
    pub fn current_page(&self) -> usize {
        let st = self.state();
        if st.single {
            return st.current;
        }
        let vv = self.adj(false).map(|a| a.value()).unwrap_or(0.0);
        Self::page_at(&st, vv + st.vh / 3.0)
    }

    /// Where you are: page and turned point at the top left, as unturned page points (for coming
    /// back to the same place).
    pub fn position(&self) -> (usize, f64) {
        match self.to_doc(0.0, 0.0) {
            Some((p, rx, ry)) => {
                let st = self.state();
                let size = st.sizes.get(p).copied().unwrap_or((1.0, 1.0));
                let (_, y) = unrotp(size, st.rot, rx.max(0.0), ry.max(0.0));
                (p, y)
            }
            None => (0, 0.0),
        }
    }

    /// Exactly what is at the top left now (page, turned points; also outside the page), for [go_to_spot].
    pub fn spot(&self) -> Option<(usize, f64, f64)> {
        self.to_doc(0.0, 0.0)
    }

    pub fn go_to_spot(&self, (page, rx, ry): (usize, f64, f64)) {
        if self.state().vw < 2.0 || page >= self.pages() {
            self.go_to(page, None, None);
            return;
        }
        if self.state().single && self.state().current != page {
            self.st().current = page;
            self.relayout();
        }
        self.place(page, rx, ry, 0.0, 0.0);
        self.notify_page();
    }

    pub fn next_page(&self) {
        let p = self.current_page();
        if p + 1 < self.pages() {
            self.go_to(p + 1, None, None);
        }
    }

    pub fn prev_page(&self) {
        let p = self.current_page();
        if p > 0 {
            self.go_to(p - 1, None, None);
        }
    }

    /// One screen further (or back) in continuous mode; a page in single page mode.
    pub fn screen(&self, forward: bool) {
        if self.state().single {
            let (ch, vh) = (self.state().content_h, self.state().vh);
            let vv = self.scroll_values().1;
            if forward && vv + vh < ch - 2.0 {
                self.configure(Some((self.scroll_values().0, vv + vh * 0.9)));
            } else if !forward && vv > 2.0 {
                self.configure(Some((self.scroll_values().0, vv - vh * 0.9)));
            } else if forward {
                self.next_page();
            } else {
                self.prev_page();
            }
            return;
        }
        if let Some(a) = self.adj(false) {
            a.set_value(a.value() + if forward { a.page_size() * 0.9 } else { -a.page_size() * 0.9 });
        }
    }

    // ---------- Settings that change the layout ----------

    pub fn set_rotation(&self, rot: u8) {
        let (p, _) = self.position();
        self.st().rot = rot % 4;
        self.relayout();
        self.place_page(p, None, None);
        self.settle();
    }

    pub fn set_fit(&self, fit: Fit) {
        let p = self.current_page();
        {
            let mut st = self.st();
            st.fit = fit;
            st.zoom = 1.0;
        }
        self.relayout();
        self.place_page(p, None, None);
        self.settle();
        self.zoomed();
    }

    pub fn set_zoom(&self, fit: Fit, zoom: f64) {
        {
            let mut st = self.st();
            st.fit = fit;
            st.zoom = zoom;
        }
        // (Read out first: place() changes the state, and it must not be borrowed any more by then.)
        let vw = self.state().vw;
        if vw > 1.0 {
            let (p, x, y) = self.to_doc(vw / 2.0, 0.0).unwrap_or((0, 0.0, 0.0));
            self.relayout();
            self.place(p, x, y, vw / 2.0, 0.0);
            self.settle();
        }
    }

    pub fn set_single(&self, single: bool) {
        let p = self.current_page();
        {
            let mut st = self.st();
            st.single = single;
            st.current = p;
        }
        self.relayout();
        self.place_page(p, None, None);
        self.settle();
    }

    pub fn set_colours(&self, c: Colours) {
        self.st().colours = c;
        self.queue_draw();
    }

    /// A finger or the mouse is selecting text now.
    pub fn selecting(&self) -> bool {
        self.imp().selecting.get()
    }

    pub fn set_marks(&self, f: impl FnOnce(&mut Marks)) {
        f(&mut self.st().marks);
        self.queue_draw();
    }

    // ---------- Zoom ----------

    /// Zooms to [zoom] (relative to the fit) keeping widget point ([ax], [ay]) still.
    pub fn zoom_at(&self, zoom: f64, ax: f64, ay: f64) {
        let Some((p, x, y)) = self.to_doc(ax, ay) else { return };
        self.zoom_keep(zoom, (p, x, y), ax, ay);
    }

    fn zoom_keep(&self, zoom: f64, at: (usize, f64, f64), ax: f64, ay: f64) {
        self.st().zoom = zoom;
        self.relayout();
        // The point under the fingers stays under them.
        let (p, x, y) = at;
        self.place(p, x, y, ax, ay);
    }

    /// Animated zoom (double-tap).
    pub fn animate_zoom(&self, to: f64, ax: f64, ay: f64) {
        let Some(at) = self.to_doc(ax, ay) else { return };
        let from = self.state().zoom;
        self.st().zooming = true;
        let weak = self.downgrade();
        let target = adw::CallbackAnimationTarget::new(move |v| {
            if let Some(me) = weak.upgrade() {
                me.zoom_keep(from + (to - from) * v, at, ax, ay);
            }
        });
        let a = adw::TimedAnimation::new(self, 0.0, 1.0, 220, target);
        a.set_easing(adw::Easing::EaseOutCubic);
        let weak = self.downgrade();
        a.connect_done(move |_| {
            if let Some(me) = weak.upgrade() {
                me.st().zooming = false;
                me.settle();
                me.zoomed();
            }
        });
        a.play();
    }

    fn zoomed(&self) {
        let f = self.imp().cb.zoomed.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    /// Zooming stopped: tiles are asked for at the scale now.
    fn settle(&self) {
        let sf = self.scale_factor() as f64;
        {
            let mut st = self.st();
            st.settled = ((st.scale * sf * SCALE_UNIT).round() as u32).max(1);
        }
        self.want_soon();
        self.queue_draw();
    }

    fn device_scale(&self) -> f64 {
        self.state().settled as f64 / SCALE_UNIT
    }

    // ---------- Scrolling ----------

    fn scrolled(&self) {
        self.queue_draw();
        self.want_soon();
        self.notify_page();
    }

    fn notify_page(&self) {
        let p = self.current_page();
        if p != self.state().last_page {
            self.st().last_page = p;
            let f = self.imp().cb.page.borrow().clone();
            if let Some(f) = f {
                f(p);
            }
        }
    }

    fn is_page_visible(&self, page: usize) -> bool {
        let (a, b) = self.visible_range(0.0);
        page >= a && page <= b
    }

    /// Pages in view (plus [extra] screens above and below).
    fn visible_range(&self, extra: f64) -> (usize, usize) {
        let vv = self.adj(false).map(|a| a.value()).unwrap_or(0.0);
        let st = self.state();
        if st.sizes.is_empty() {
            return (1, 0);
        }
        if st.single {
            return (st.current, st.current);
        }
        let top = vv - st.vh * extra;
        let bottom = vv + st.vh * (1.0 + extra);
        (Self::page_at(&st, top.max(0.0)), Self::page_at(&st, bottom))
    }

    fn want_soon(&self) {
        if self.state().wanted_queued {
            return;
        }
        self.st().wanted_queued = true;
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(me) = weak.upgrade() {
                me.st().wanted_queued = false;
                me.update_wanted();
            }
        });
    }

    /// Tiles of [page] that cover content rows [y0]..[y1] (content coordinates).
    fn tiles_for(&self, page: usize, y0: f64, y1: f64, out: &mut Vec<JobKey>) {
        let (hv, _) = self.scroll_values();
        let ds = self.device_scale();
        let st = self.state();
        let sf = ds / st.scale.max(1e-6);
        let size = st.sizes[page];
        let (dw, dh) = pool::device_size(size, st.rot, ds);
        if dw <= (PREVIEW_W as f64 * 1.15) as i32 {
            return;
        }
        let (px, pt) = (Self::page_x(&st, page), Self::page_top(&st, page));
        // The visible part in device pixels of the page.
        let vx0 = ((hv - px) * sf).max(0.0);
        let vx1 = ((hv + st.vw - px) * sf).min(dw as f64);
        let vy0 = ((y0 - pt) * sf).max(0.0);
        let vy1 = ((y1 - pt) * sf).min(dh as f64);
        if vx1 <= vx0 || vy1 <= vy0 {
            return;
        }
        let t = TILE as f64;
        let (tx0, tx1) = ((vx0 / t) as u16, ((vx1 - 0.5) / t) as u16);
        let (ty0, ty1) = ((vy0 / t) as u16, ((vy1 - 0.5) / t) as u16);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                out.push(JobKey::Tile { page: page as u32, scale: st.settled, rot: st.rot, tx, ty });
            }
        }
    }

    fn update_wanted(&self) {
        let Some(render) = self.state().render.clone() else { return };
        if self.state().sizes.is_empty() || self.state().vw < 2.0 {
            return;
        }
        let rot = self.state().rot;
        let zooming = self.state().zooming;
        let vv = self.scroll_values().1;
        let vh = self.state().vh;
        let (a, b) = self.visible_range(0.0);
        let (pa, pb) = self.visible_range(1.5);
        let mut jobs = vec![];
        for p in a..=b {
            jobs.push(JobKey::Preview { page: p as u32, rot });
        }
        if !zooming {
            for p in a..=b {
                self.tiles_for(p, vv, vv + vh, &mut jobs);
            }
        }
        // What's next when reading on, then what's above.
        for p in (b + 1..=pb).chain((pa..a).rev()) {
            jobs.push(JobKey::Preview { page: p as u32, rot });
        }
        if !zooming {
            let (_, nb) = self.visible_range(1.0);
            for p in a..=nb {
                self.tiles_for(p, vv + vh, vv + 2.0 * vh, &mut jobs);
            }
        }
        render.want(render::VIEW, jobs);
    }

    // ---------- Drawing ----------

    fn draw(&self, s: &gtk::Snapshot) {
        let Some(render) = self.state().render.clone() else { return };
        render.frame();
        let (hv, vv) = self.scroll_values();
        let sf = self.scale_factor() as f64;
        let (a, b) = self.visible_range(0.0);
        if a > b {
            return;
        }
        let ds = self.device_scale();
        let pal = crate::theme::palette();
        let accent = gdk::RGBA::new(pal.accent.0, pal.accent.1, pal.accent.2, 1.0);
        let snap = |v: f64| (v * sf).round() / sf;
        let st = self.state();
        let cm = colour_matrix(st.colours);
        for p in a..=b {
            let size = st.sizes[p];
            let (tw, th) = pool::turned(size, st.rot);
            let x = snap(Self::page_x(&st, p) - hv);
            let y = snap(Self::page_top(&st, p) - vv);
            let (w, h) = (tw * st.scale, th * st.scale);
            let page_rect = graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
            if !pal.dark && st.colours == Colours::Normal {
                let outline = gsk::RoundedRect::from_rect(page_rect, 0.0);
                s.append_outset_shadow(&outline, &gdk::RGBA::new(0.0, 0.0, 0.0, 0.12), 0.0, 1.0, 0.0, 3.0);
            }
            if let Some((m, o)) = &cm {
                s.push_color_matrix(m, o);
            }
            s.push_clip(&page_rect);
            s.append_color(&gdk::RGBA::WHITE, &page_rect);
            let preview = render.get(&JobKey::Preview { page: p as u32, rot: st.rot });
            match &preview {
                Some(t) => s.append_scaled_texture(t, gsk::ScalingFilter::Linear, &page_rect),
                None => {
                    // The page number while it's drawn.
                    let l = self.create_pango_layout(Some(&(p + 1).to_string()));
                    let (lw, lh) = l.pixel_size();
                    s.save();
                    s.translate(&graphene::Point::new((x + w / 2.0 - lw as f64 / 2.0) as f32, (y + (h / 2.0).min(st.vh / 2.0) - lh as f64 / 2.0) as f32));
                    s.append_layout(&l, &gdk::RGBA::new(0.6, 0.6, 0.6, 1.0));
                    s.restore();
                }
            }
            let (dw, dh) = pool::device_size(size, st.rot, ds);
            if dw > (PREVIEW_W as f64 * 1.15) as i32 {
                let k = st.scale / ds.max(1e-6);
                // Tiles drawn at another zoom first (stretched), then the right ones over them.
                let mut others = render.other_tiles(p as u32, st.rot, st.settled);
                others.sort_by_key(|(k, _)| match k {
                    JobKey::Tile { scale, .. } => *scale,
                    _ => 0,
                });
                for (key, tex) in others {
                    if let JobKey::Tile { scale, tx, ty, .. } = key {
                        let os = scale as f64 / SCALE_UNIT;
                        let (odw, odh) = pool::device_size(size, st.rot, os);
                        let (tx0, ty0, tw0, th0) = pool::tile_rect(odw, odh, tx, ty);
                        let kk = st.scale / os;
                        let r = graphene::Rect::new((x + tx0 as f64 * kk) as f32, (y + ty0 as f64 * kk) as f32, (tw0 as f64 * kk) as f32, (th0 as f64 * kk) as f32);
                        if r.intersection(&graphene::Rect::new(0.0, 0.0, st.vw as f32, st.vh as f32)).is_some() {
                            s.append_scaled_texture(&tex, gsk::ScalingFilter::Linear, &r);
                        }
                    }
                }
                let t = TILE as f64;
                let nx = (dw as f64 / t).ceil() as u16;
                let ny = (dh as f64 / t).ceil() as u16;
                let vx0 = ((-x) / k).max(0.0);
                let vx1 = ((st.vw - x) / k).min(dw as f64);
                let vy0 = ((-y) / k).max(0.0);
                let vy1 = ((st.vh - y) / k).min(dh as f64);
                if vx1 > vx0 && vy1 > vy0 {
                    let (tx0, tx1) = ((vx0 / t) as u16, (((vx1 - 0.5) / t) as u16).min(nx.saturating_sub(1)));
                    let (ty0, ty1) = ((vy0 / t) as u16, (((vy1 - 0.5) / t) as u16).min(ny.saturating_sub(1)));
                    for ty in ty0..=ty1 {
                        for tx in tx0..=tx1 {
                            let key = JobKey::Tile { page: p as u32, scale: st.settled, rot: st.rot, tx, ty };
                            if let Some(tex) = render.get(&key) {
                                let (x0, y0, tw, th) = pool::tile_rect(dw, dh, tx, ty);
                                let r = graphene::Rect::new((x + x0 as f64 * k) as f32, (y + y0 as f64 * k) as f32, (tw as f64 * k) as f32, (th as f64 * k) as f32);
                                let filter = if (k - 1.0 / sf).abs() < 1e-3 { gsk::ScalingFilter::Nearest } else { gsk::ScalingFilter::Linear };
                                s.append_scaled_texture(&tex, filter, &r);
                            }
                        }
                    }
                }
            }
            s.pop();
            if cm.is_some() {
                s.pop();
            }
            // Marks, outside the colour change so they keep the app's colours.
            let to_w = |r: &Rect| {
                let (ax, ay) = rotp(size, st.rot, r.x1, r.y1);
                let (bx, by) = rotp(size, st.rot, r.x2, r.y2);
                graphene::Rect::new((x + ax.min(bx) * st.scale) as f32, (y + ay.min(by) * st.scale) as f32, ((ax - bx).abs() * st.scale) as f32, ((ay - by).abs() * st.scale) as f32)
            };
            if let Some(fs) = st.marks.fields.get(&p) {
                for r in fs {
                    let wr = to_w(r);
                    s.append_color(&gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 0.12), &wr);
                    let rr = gsk::RoundedRect::from_rect(wr, 2.0);
                    let c = gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 0.55);
                    s.append_border(&rr, &[1.0; 4], &[c, c, c, c]);
                }
            }
            if let Some(hs) = st.marks.hits.get(&p) {
                for r in hs {
                    s.append_color(&gdk::RGBA::new(1.0, 0.8, 0.1, 0.35), &to_w(&r.grow(0.5)));
                }
            }
            if let Some((cp, r)) = &st.marks.current {
                if *cp == p {
                    let wr = to_w(&r.grow(1.0));
                    s.append_color(&gdk::RGBA::new(1.0, 0.55, 0.0, 0.45), &wr);
                    let rr = gsk::RoundedRect::from_rect(wr, 2.0);
                    let c = gdk::RGBA::new(1.0, 0.45, 0.0, 1.0);
                    s.append_border(&rr, &[2.0; 4], &[c, c, c, c]);
                }
            }
            if let Some((sp, rs)) = &st.marks.selection {
                if *sp == p {
                    for r in rs {
                        s.append_color(&gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 0.38), &to_w(r));
                    }
                }
            }
            if let Some((hp, h1, h2)) = &st.marks.handles {
                if *hp == p {
                    for (hx, hy) in [h1, h2] {
                        let (rx, ry) = rotp(size, st.rot, *hx, *hy);
                        let (cx, cy) = (x + rx * st.scale, y + ry * st.scale);
                        let r = graphene::Rect::new((cx - 9.0) as f32, (cy - 1.0) as f32, 18.0, 18.0);
                        s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 9.0));
                        s.append_color(&accent, &r);
                        s.pop();
                    }
                }
            }
        }
    }

    // ---------- Touch and mouse ----------

    fn gestures(&self) {
        // Pinch.
        let pinch = gtk::GestureZoom::new();
        let start: Rc<Cell<(f64, usize, f64, f64)>> = Rc::new(Cell::new((1.0, 0, 0.0, 0.0)));
        {
            let (st0, weak) = (start.clone(), self.downgrade());
            pinch.connect_begin(move |g, _| {
                let Some(me) = weak.upgrade() else { return };
                g.set_state(gtk::EventSequenceState::Claimed);
                let (cx, cy) = g.bounding_box_center().unwrap_or((me.state().vw / 2.0, me.state().vh / 2.0));
                if let Some((p, x, y)) = me.to_doc(cx, cy) {
                    st0.set((me.state().zoom, p, x, y));
                    me.st().zooming = true;
                }
            });
            let (st0, weak) = (start.clone(), self.downgrade());
            pinch.connect_scale_changed(move |g, scale| {
                let Some(me) = weak.upgrade() else { return };
                if !me.state().zooming {
                    return;
                }
                let (z0, p, x, y) = st0.get();
                let (cx, cy) = g.bounding_box_center().unwrap_or((me.state().vw / 2.0, me.state().vh / 2.0));
                me.zoom_keep(z0 * scale, (p, x, y), cx, cy);
            });
            let weak = self.downgrade();
            let end = move || {
                if let Some(me) = weak.upgrade() {
                    if me.state().zooming {
                        me.st().zooming = false;
                        me.settle();
                        me.zoomed();
                    }
                }
            };
            let e2 = end.clone();
            pinch.connect_end(move |_, _| e2());
            pinch.connect_cancel(move |_, _| end());
        }
        self.add_controller(pinch);

        // Taps and double-taps.
        let click = gtk::GestureClick::new();
        click.set_button(0);
        {
            let weak = self.downgrade();
            click.connect_pressed(move |g, n, x, y| {
                let Some(me) = weak.upgrade() else { return };
                me.grab_focus();
                me.imp().press.set((x, y));
                me.imp().held.set(false);
                if n == 2 && g.current_button() <= 1 {
                    if let Some(id) = me.imp().tap_timer.take() {
                        id.remove();
                    }
                    me.double_tap(x, y);
                }
            });
            let weak = self.downgrade();
            click.connect_released(move |g, n, x, y| {
                let Some(me) = weak.upgrade() else { return };
                if n != 1 || g.current_button() > 1 {
                    return;
                }
                // (The mouse button let go after text was selected: that isn't a tap, which would take the selection away.)
                let (px, py) = me.imp().press.get();
                if me.imp().held.get() || (x - px).hypot(y - py) > 8.0 {
                    return;
                }
                let w2 = me.downgrade();
                let id = glib::timeout_add_local_once(std::time::Duration::from_millis(230), move || {
                    if let Some(me) = w2.upgrade() {
                        me.imp().tap_timer.take();
                        let f = me.imp().cb.tap.borrow().clone();
                        if let Some(f) = f {
                            f(x, y);
                        }
                    }
                });
                if let Some(old) = me.imp().tap_timer.replace(Some(id)) {
                    old.remove();
                }
            });
        }
        self.add_controller(click);

        // Long press selects text; dragging on extends it.
        let lp = gtk::GestureLongPress::new();
        let drag = gtk::GestureDrag::new();
        drag.set_button(0);
        {
            let weak = self.downgrade();
            lp.connect_pressed(move |g, x, y| {
                let Some(me) = weak.upgrade() else { return };
                let f = me.imp().cb.long_press.borrow().clone();
                if f.is_some_and(|f| f(x, y)) {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    me.imp().selecting.set(true);
                    me.imp().held.set(true);
                    crate::app::haptic(crate::haptic::FIRM);
                }
            });
            let weak = self.downgrade();
            drag.connect_drag_begin(move |g, x, y| {
                let Some(me) = weak.upgrade() else { return };
                me.imp().drag_start.set((x, y));
                me.imp().selecting.set(false);
                let mouse = g.current_event_device().is_some_and(|d| d.source() == gdk::InputSource::Mouse) && g.current_button() == 1;
                let f = me.imp().cb.drag_begin.borrow().clone();
                if f.is_some_and(|f| f(x, y, mouse)) {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    me.imp().selecting.set(true);
                }
            });
            let weak = self.downgrade();
            drag.connect_drag_update(move |_, dx, dy| {
                let Some(me) = weak.upgrade() else { return };
                if !me.imp().selecting.get() {
                    return;
                }
                let (x0, y0) = me.imp().drag_start.get();
                let f = me.imp().cb.drag_update.borrow().clone();
                if let Some(f) = f {
                    f(x0 + dx, y0 + dy);
                }
            });
            let weak = self.downgrade();
            drag.connect_drag_end(move |_, dx, dy| {
                let Some(me) = weak.upgrade() else { return };
                if me.imp().selecting.replace(false) {
                    let f = me.imp().cb.drag_end.borrow().clone();
                    if let Some(f) = f {
                        f(!me.imp().held.get() && dx.hypot(dy) <= 8.0);
                    }
                }
            });
        }
        drag.group_with(&lp);
        self.add_controller(lp);
        self.add_controller(drag);

        // Swipe sideways for the next page, one page at a time.
        let swipe = gtk::GestureSwipe::new();
        {
            // To the right the page around this would take the finger and go back to the list. From the left edge it still does.
            let from = std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0)));
            let start = from.clone();
            swipe.connect_begin(move |g, q| start.set(g.point(q).unwrap_or_default()));
            let weak = self.downgrade();
            swipe.connect_update(move |g, q| {
                let (Some(me), Some((x, y)), (x0, y0)) = (weak.upgrade(), g.point(q), from.get()) else { return };
                let turns = {
                    let st = me.state();
                    st.single && !st.zooming && st.content_w <= st.vw + 1.0
                };
                if turns && !me.imp().selecting.get() && x0 >= 24.0 && x - x0 > 8.0 && x - x0 > 2.0 * (y - y0).abs() {
                    g.set_state(gtk::EventSequenceState::Claimed);
                }
            });
            let weak = self.downgrade();
            swipe.connect_swipe(move |_, vx, vy| {
                let Some(me) = weak.upgrade() else { return };
                let (single, cw, vw) = {
                    let st = me.state();
                    (st.single, st.content_w, st.vw)
                };
                if !single || me.state().zooming || me.imp().selecting.get() || cw > vw + 1.0 {
                    return;
                }
                if vx.abs() > 350.0 && vx.abs() > 1.5 * vy.abs() {
                    if vx < 0.0 { me.next_page() } else { me.prev_page() }
                }
            });
        }
        self.add_controller(swipe);

        // Mouse: Ctrl + scroll zooms; in single page mode the wheel turns pages.
        let motion = gtk::EventControllerMotion::new();
        {
            let weak = self.downgrade();
            motion.connect_motion(move |_, x, y| {
                if let Some(me) = weak.upgrade() {
                    me.st().pointer = (x, y);
                }
            });
        }
        self.add_controller(motion);
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        {
            let weak = self.downgrade();
            scroll.connect_scroll(move |c, _dx, dy| {
                let Some(me) = weak.upgrade() else { return glib::Propagation::Proceed };
                if c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                    let (x, y) = me.state().pointer;
                    let z = me.state().zoom * (-dy * 0.12).exp();
                    me.zoom_at(z, x, y);
                    me.settle();
                    me.zoomed();
                    return glib::Propagation::Stop;
                }
                let (single, ch, vh) = {
                    let st = me.state();
                    (st.single, st.content_h, st.vh)
                };
                if single && ch <= vh + 1.0 && dy.abs() > 0.1 {
                    let now = glib::monotonic_time();
                    if now - me.state().wheel_at > 250_000 {
                        me.st().wheel_at = now;
                        if dy > 0.0 { me.next_page() } else { me.prev_page() }
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        self.add_controller(scroll);
    }

    pub fn double_tap(&self, x: f64, y: f64) {
        let z = self.state().zoom;
        let to = if z > 1.15 { 1.0 } else { 2.5 };
        self.animate_zoom(to, x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_round_trips() {
        let size = (100.0, 200.0);
        for rot in 0..4 {
            let (rx, ry) = rotp(size, rot, 10.0, 30.0);
            assert_eq!(unrotp(size, rot, rx, ry), (10.0, 30.0), "rot {rot}");
        }
        assert_eq!(rotp(size, 1, 0.0, 0.0), (200.0, 0.0));
    }

    #[test]
    fn night_turns_white_dark_and_keeps_red_reddish() {
        let Some((m, o)) = colour_matrix(Colours::Night) else { panic!() };
        let apply = |c: [f32; 3]| {
            let v = graphene::Vec4::new(c[0], c[1], c[2], 1.0);
            let r = m.transform_vec4(&v);
            [r.x() + o.x(), r.y() + o.y(), r.z() + o.z()]
        };
        let white = apply([1.0, 1.0, 1.0]);
        assert!(white.iter().all(|v| (*v - 0.06).abs() < 0.01), "{white:?}");
        let black = apply([0.0, 0.0, 0.0]);
        assert!(black.iter().all(|v| (*v - 0.94).abs() < 0.01));
        let red = apply([1.0, 0.0, 0.0]);
        assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
    }
}

/// Disconnects `h` from `a` unless it's gone already (a closed screen's adjustments lose their
/// handlers when the screen is freed, release.rs).
fn disconnect_adj(a: &gtk::Adjustment, h: glib::SignalHandlerId) {
    use glib::translate::ToGlibPtr;
    let ptr: *mut glib::gobject_ffi::GObject = a.upcast_ref::<glib::Object>().to_glib_none().0;
    // SAFETY: a live object and a handler id it was given.
    if unsafe { glib::gobject_ffi::g_signal_handler_is_connected(ptr, h.as_raw()) } != 0 {
        a.disconnect(h);
    }
}
