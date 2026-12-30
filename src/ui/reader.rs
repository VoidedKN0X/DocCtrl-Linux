// SPDX-License-Identifier: GPL-3.0-only
//! The reader for PDFs, comic books and images: the page view with its top bar, search, text
//! selection, links, form fields, the page number and fast scroller, the menu, and presentation
//! mode. Where you were (page, zoom, rotation) is saved to the recent documents.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::data::recents;
use crate::doc::pdf::{self, FieldKind, Info, PageInfo, PageText};
use crate::doc::pool::{Control, JobKey, Pool};
use crate::doc::{self, Kind, Rect, Target, images};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::docview::{Colours, DocView, Fit};
use crate::ui::render::Render;
use crate::ui::widgets::*;
use crate::ui::window::Window;

/// Render workers per PDF (each with its own copy of the document).
const PDF_WORKERS: usize = 2;
const IMAGE_WORKERS: usize = 3;

thread_local! {
    static OPEN: RefCell<Vec<Weak<Reader>>> = const { RefCell::new(vec![]) };
}

/// Saves where you are in every open document (the window closes or loses focus).
pub fn save_all() {
    let list: Vec<Rc<Reader>> = OPEN.with(|o| o.borrow().iter().filter_map(|w| w.upgrade()).collect());
    for r in list {
        r.save_state();
    }
    crate::ui::epub_view::save_all();
}

/// A copy of a file that isn't on this phone's disk (from another app or a network place), in the
/// cache while it's open.
pub struct TempFile(pub PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opens a file: PDFs, comics and images here, e-books in the e-book reader.
pub fn open_file(win: &Window, file: &gio::File, page: Option<usize>) {
    let (w, file) = (win.clone(), file.clone());
    rt::spawn_local(async move {
        let uri = file.uri().to_string();
        let name = file.query_info_future("standard::display-name", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await.ok().map(|i| i.display_name().to_string()).or_else(|| file.basename().map(|b| b.to_string_lossy().to_string())).unwrap_or_else(|| uri.clone());
        let (path, temp) = match file.path() {
            Some(p) => (p, None),
            None => match file.load_contents_future().await {
                Ok((bytes, _)) => {
                    let dir = crate::data::paths::open_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let p = dir.join(format!("{}-{}", std::process::id(), name.replace('/', "_")));
                    // Readable only by you while it's there.
                    use std::io::Write;
                    use std::os::unix::fs::OpenOptionsExt;
                    if std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p).and_then(|mut f| f.write_all(&bytes)).is_err() {
                        w.toast(t("Couldn't open the file"));
                        return;
                    }
                    (p.clone(), Some(Rc::new(TempFile(p))))
                }
                Err(e) => {
                    w.toast(&f("Couldn't open {name}", &[("name", &name)]));
                    debug!("open: {}", e.message());
                    return;
                }
            },
        };
        let p2 = path.clone();
        let head = rt::thread(move || {
            use std::io::Read;
            let mut b = vec![0u8; 4096];
            let n = std::fs::File::open(&p2).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
            b.truncate(n);
            b
        })
        .await;
        if head.is_empty() && !path.exists() {
            w.toast(&f("Couldn't open {name}", &[("name", &name)]));
            return;
        }
        match doc::kind_for(&name, Some(&head)) {
            None => w.toast(t("DocCtrl can't open this kind of file")),
            Some(Kind::Epub) => crate::ui::epub_view::open(&w, path, uri, name, temp),
            Some(k) => open_paged(&w, k, path, uri, name, temp, page),
        }
    });
}

/// Opens a recent document again.
pub fn open_recent(win: &Window, r: &recents::Recent) {
    open_file(win, &gio::File::for_uri(&r.uri), None);
}

struct Loaded {
    render: Rc<Render>,
    sizes: Vec<(f64, f64)>,
    labels: Option<Vec<String>>,
    info: Option<Info>,
    print: Option<pdf::Doc>,
}

enum LoadResult {
    Ok(Vec<(f64, f64)>, Option<Vec<String>>, Vec<Box<dyn crate::doc::pool::Backend>>, Option<Info>, Option<pdf::Doc>),
    Password,
    Failed(String),
}

fn load(kind: Kind, path: PathBuf, password: Option<String>) -> LoadResult {
    match kind {
        Kind::Pdf => match pdf::open_all(&pdf::Src::File(path), password.as_deref(), PDF_WORKERS) {
            Ok(o) => LoadResult::Ok(o.sizes, o.labels, o.renderers, Some(o.info), Some(o.print)),
            Err(pdf::OpenError::Password) => LoadResult::Password,
            // Poppler's own message is English and technical: the friendly, translated one instead.
            Err(pdf::OpenError::Other(m)) => {
                debug!("open: {m}");
                LoadResult::Failed(String::new())
            }
        },
        Kind::Comic | Kind::Image => {
            let r = if kind == Kind::Comic { images::open_comic(&path) } else { images::open_image(&path) };
            match r {
                Ok((srcs, sizes)) => {
                    let (srcs, shared) = (std::sync::Arc::new(srcs), std::sync::Arc::new(sizes.clone()));
                    let backends: Vec<Box<dyn crate::doc::pool::Backend>> = (0..IMAGE_WORKERS).map(|_| Box::new(images::Renderer::new(srcs.clone(), shared.clone())) as Box<dyn crate::doc::pool::Backend>).collect();
                    LoadResult::Ok(sizes, None, backends, None, None)
                }
                Err(m) => LoadResult::Failed(m),
            }
        }
        Kind::Epub => LoadResult::Failed(String::new()),
    }
}

fn open_paged(win: &Window, kind: Kind, path: PathBuf, uri: String, name: String, temp: Option<Rc<TempFile>>, page: Option<usize>) {
    let tv = adw::ToolbarView::new();
    let bar = BackBar::new(&name, None);
    tv.add_top_bar(&bar.hb);
    tv.set_content(Some(&spinner()));
    let np = adw::NavigationPage::builder().title(&name).child(&tv).build();
    win.push(&np);
    let ctx = Rc::new((win.clone(), kind, path, uri, name, temp, page, np, tv));
    attempt(ctx, None);
}

type Ctx = Rc<(Window, Kind, PathBuf, String, String, Option<Rc<TempFile>>, Option<usize>, adw::NavigationPage, adw::ToolbarView)>;

fn attempt(ctx: Ctx, password: Option<String>) {
    rt::spawn_local(async move {
        let (kind, path) = (ctx.1, ctx.2.clone());
        let had_password = password.is_some();
        let pw = password.clone();
        let r = rt::thread(move || load(kind, path, pw)).await;
        let (win, np, tv) = (&ctx.0, &ctx.7, &ctx.8);
        match r {
            LoadResult::Password => tv.set_content(Some(&password_view(ctx.clone(), had_password))),
            LoadResult::Failed(m) => {
                let body = if m.is_empty() { t("The file is damaged or isn't a kind DocCtrl can read.").to_string() } else { m };
                tv.set_content(Some(&message_view("dialog-warning-symbolic", &f("Couldn't open {name}", &[("name", &ctx.4)]), Some(&body), None)));
            }
            LoadResult::Ok(sizes, labels, backends, info, print) => {
                let (pool, rx) = Pool::new(backends);
                let render = Render::new(pool, rx, sizes.clone());
                let loaded = Loaded { render, sizes, labels, info, print };
                Reader::build(win, np, tv, kind, &ctx.2, &ctx.3, &ctx.4, ctx.5.clone(), ctx.6, loaded, had_password);
            }
        }
    });
}

/// "This PDF is protected": the password field. The password is never saved.
fn password_view(ctx: Ctx, wrong: bool) -> gtk::Widget {
    let col = column();
    col.set_valign(gtk::Align::Center);
    col.set_vexpand(true);
    let tile = gtk::Box::builder().css_classes(["message-tile"]).halign(gtk::Align::Center).build();
    let i = icon("system-lock-screen-symbolic", 30, &["dim-label"]);
    i.set_hexpand(true);
    tile.append(&i);
    col.append(&tile);
    let tl = gtk::Label::builder().label(t("This document is protected")).wrap(true).justify(gtk::Justification::Center).css_classes(["title-3"]).build();
    col.append(&tl);
    let msg = label(if wrong { t("That password isn't right. Try again.") } else { t("Enter its password to open it. DocCtrl doesn't keep it.") }, &[if wrong { "error" } else { "dim-label" }]);
    msg.set_justify(gtk::Justification::Center);
    msg.set_xalign(0.5);
    col.append(&msg);
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    let e = adw::PasswordEntryRow::builder().title(t("Password")).build();
    crate::ui::hint::fits(&e);
    list.append(&e);
    col.append(&list);
    let go = {
        let (ctx, e) = (ctx.clone(), e.clone());
        Rc::new(move || {
            let pw = e.text().to_string();
            if pw.is_empty() {
                return;
            }
            ctx.8.set_content(Some(&spinner()));
            attempt(ctx.clone(), Some(pw));
        })
    };
    let g2 = go.clone();
    e.connect_entry_activated(move |_| g2());
    let b = wide_button("document-open-symbolic", t("Open"), true, move || go());
    col.append(&b);
    // For checks on a device: DOCCTRL_PASSWORD fills it in.
    if let Ok(p) = hook!("DOCCTRL_PASSWORD") {
        unsafe { std::env::remove_var("DOCCTRL_PASSWORD") };
        e.set_text(&p);
        let b2 = b.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || b2.emit_clicked());
    }
    let e2 = e.clone();
    glib::idle_add_local_once(move || {
        e2.grab_focus();
    });
    scrolled(&col).upcast()
}

/// Selected text on a page: character indices.
#[derive(Clone)]
struct Sel {
    page: usize,
    anchor: usize,
    focus: usize,
    text: Rc<PageText>,
    /// Which end a handle drag moves (true: the start).
    moving_start: bool,
}

#[derive(Default)]
struct Search {
    query: String,
    /// Matches per page, in page order.
    hits: BTreeMap<usize, Vec<Rect>>,
    /// The match you're on: (page, index on the page).
    current: Option<(usize, usize)>,
    done: bool,
    searched: usize,
}

pub struct Reader {
    win: Window,
    kind: Kind,
    uri: String,
    name: String,
    path: PathBuf,
    _temp: Option<Rc<TempFile>>,
    /// The reader's page (weak: the page owns the reader, see [build]).
    page_widget: glib::WeakRef<adw::NavigationPage>,
    tv: adw::ToolbarView,
    view: DocView,
    sc: gtk::ScrolledWindow,
    render: Rc<Render>,
    info: Option<Info>,
    print_doc: RefCell<Option<pdf::Doc>>,
    labels: Option<Vec<String>>,
    sizes: Vec<(f64, f64)>,
    protected: bool,
    subtitle: gtk::Label,
    pill: gtk::Label,
    pill_rev: gtk::Revealer,
    pill_timer: RefCell<Option<glib::SourceId>>,
    handle: gtk::Box,
    handle_rev: gtk::Revealer,
    sel_bar: gtk::Revealer,
    search_rev: gtk::Revealer,
    search_entry: gtk::SearchEntry,
    search_count: gtk::Label,
    exit_rev: gtk::Revealer,
    infos: RefCell<HashMap<usize, Rc<PageInfo>>>,
    infos_asked: RefCell<HashSet<usize>>,
    texts: RefCell<HashMap<usize, Rc<PageText>>>,
    texts_asked: RefCell<HashSet<usize>>,
    sel: RefCell<Option<Sel>>,
    search: RefCell<Search>,
    search_timer: RefCell<Option<glib::SourceId>>,
    dirty: Cell<bool>,
    presenting: Cell<bool>,
    before_present: Cell<(bool, Fit, f64)>,
    chrome: Cell<bool>,
    save_timer: RefCell<Option<glib::SourceId>>,
    inhibit: Cell<u32>,
    colours_key: RefCell<String>,
    /// Where a link jump came from (for "Back").
    back_to: Cell<Option<(usize, f64, f64)>>,
    /// The message that offers "Back".
    jumped: RefCell<Option<adw::Toast>>,
    actions: gio::SimpleActionGroup,
    menu_button: gtk::MenuButton,
    thumb_listener: Cell<u64>,
    /// What was kept of this document couldn't be read yet; and how it was shown at first.
    late: Cell<Option<(Fit, f64, u8)>>,
}

impl Reader {
    #[allow(clippy::too_many_arguments)]
    fn build(win: &Window, np: &adw::NavigationPage, tv: &adw::ToolbarView, kind: Kind, path: &Path, uri: &str, name: &str, temp: Option<Rc<TempFile>>, page: Option<usize>, l: Loaded, protected: bool) {
        let s = crate::data::settings::load();
        let rec = recents::get(uri);
        let view = DocView::new();
        let sc = gtk::ScrolledWindow::builder().child(&view).hexpand(true).vexpand(true).kinetic_scrolling(true).build();
        sc.add_css_class("reader-scroll");
        let n = l.sizes.len();

        // The top bar: back, the name with the page under it, search and the menu.
        let leave_to: Rc<RefCell<Weak<Reader>>> = Rc::new(RefCell::new(Weak::new()));
        let lt = leave_to.clone();
        let bar = BackBar::new(
            "",
            Some(Box::new(move || {
                if let Some(me) = lt.borrow().upgrade() {
                    me.leave();
                }
            })),
        );
        let titles = vbox(0);
        titles.set_valign(gtk::Align::Center);
        let title = gtk::Label::builder().label(name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["reader-title"]).build();
        // On two lines when large: "Pagina 1 van 12 · …" at large text in Dutch or German widened the bar past the window.
        let subtitle = gtk::Label::builder().label("").xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label"]).build();
        titles.append(&title);
        titles.append(&subtitle);
        titles.set_hexpand(true);
        bar.hb.pack_start(&titles);
        // The loading page's bars go: the reader gets a toolbar view of its own.
        let _ = tv;
        let fresh = adw::ToolbarView::new();
        fresh.add_top_bar(&bar.hb);

        // Search, under the top bar.
        let search_entry = gtk::SearchEntry::builder().hexpand(true).placeholder_text(t("Find in document")).build();
        crate::ui::hint::fits(&search_entry);
        let search_count = gtk::Label::builder().css_classes(["mono", "dim-label"]).build();
        let sbox = hbox(6);
        sbox.add_css_class("search-strip");
        sbox.append(&search_entry);
        // (Large text: what you type stands on a line of its own, with the matches and buttons under it.)
        search_entry.set_width_chars(5);
        let tools = hbox(6);
        tools.set_halign(gtk::Align::End);
        tools.append(&search_count);
        sbox.append(&tools);
        crate::ui::fit::row(&sbox);
        let search_rev = gtk::Revealer::builder().child(&sbox).reveal_child(false).transition_type(gtk::RevealerTransitionType::SlideDown).build();
        fresh.add_top_bar(&search_rev);

        // Overlays: page number pill, fast scroller, selection bar, presentation exit.
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&sc));
        let pill = gtk::Label::builder().css_classes(["page-pill"]).build();
        let pill_btn = gtk::Button::builder().child(&pill).css_classes(["page-pill-button"]).tooltip_text(t("Go to page")).build();
        let pill_rev = gtk::Revealer::builder().child(&pill_btn).transition_type(gtk::RevealerTransitionType::Crossfade).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(28).reveal_child(true).build();
        overlay.add_overlay(&pill_rev);
        let handle = gtk::Box::builder().css_classes(["fast-handle"]).width_request(8).height_request(56).halign(gtk::Align::End).valign(gtk::Align::Start).build();
        let handle_area = gtk::Box::builder().width_request(36).halign(gtk::Align::End).valign(gtk::Align::Fill).build();
        handle_area.append(&handle);
        handle.set_margin_end(4);
        let handle_rev = gtk::Revealer::builder().child(&handle_area).transition_type(gtk::RevealerTransitionType::Crossfade).halign(gtk::Align::End).valign(gtk::Align::Fill).reveal_child(false).build();
        overlay.add_overlay(&handle_rev);
        let sel_box = hbox(4);
        sel_box.add_css_class("selection-bar");
        let sel_bar = gtk::Revealer::builder().child(&sel_box).transition_type(gtk::RevealerTransitionType::SlideUp).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(84).reveal_child(false).build();
        overlay.add_overlay(&sel_bar);
        let exit_btn = gtk::Button::builder().icon_name("window-close-symbolic").css_classes(["square-button", "osd"]).tooltip_text(t("Stop presenting")).halign(gtk::Align::End).valign(gtk::Align::Start).margin_top(16).margin_end(16).build();
        let exit_rev = gtk::Revealer::builder().child(&exit_btn).transition_type(gtk::RevealerTransitionType::Crossfade).halign(gtk::Align::End).valign(gtk::Align::Start).reveal_child(false).build();
        overlay.add_overlay(&exit_rev);
        fresh.set_content(Some(&overlay));
        np.set_child(Some(&fresh));
        let tv = fresh;

        let colours_key = rec.as_ref().and_then(|r| r.colours.clone()).unwrap_or_else(|| s.colours.clone());
        let me = Rc::new(Reader {
            win: win.clone(),
            kind,
            uri: uri.to_string(),
            name: name.to_string(),
            path: path.to_path_buf(),
            _temp: temp,
            page_widget: np.downgrade(),
            tv: tv.clone(),
            view: view.clone(),
            sc: sc.clone(),
            render: l.render.clone(),
            info: l.info,
            print_doc: RefCell::new(l.print),
            labels: l.labels,
            sizes: l.sizes,
            protected,
            subtitle,
            pill,
            pill_rev,
            pill_timer: RefCell::new(None),
            handle,
            handle_rev,
            sel_bar,
            search_rev,
            search_entry,
            search_count,
            exit_rev,
            infos: RefCell::new(HashMap::new()),
            infos_asked: RefCell::new(HashSet::new()),
            texts: RefCell::new(HashMap::new()),
            texts_asked: RefCell::new(HashSet::new()),
            sel: RefCell::new(None),
            search: RefCell::new(Search::default()),
            search_timer: RefCell::new(None),
            dirty: Cell::new(false),
            presenting: Cell::new(false),
            before_present: Cell::new((false, Fit::Width, 1.0)),
            chrome: Cell::new(true),
            save_timer: RefCell::new(None),
            inhibit: Cell::new(0),
            colours_key: RefCell::new(colours_key),
            back_to: Cell::new(None),
            jumped: RefCell::new(None),
            actions: gio::SimpleActionGroup::new(),
            menu_button: gtk::MenuButton::builder().icon_name("view-more-symbolic").css_classes(["square-button"]).tooltip_text(t("More")).valign(gtk::Align::Center).build(),
            thumb_listener: Cell::new(0),
            late: Cell::new(None),
        });
        OPEN.with(|o| o.borrow_mut().push(Rc::downgrade(&me)));

        // Back asks first when a filled-in form isn't saved.
        leave_to.replace(Rc::downgrade(&me));
        let _ = &titles;
        if me.info.is_some() {
            let weak = Rc::downgrade(&me);
            bar.pack_end(&square_button("system-search-symbolic", t("Find in document"), move || {
                if let Some(me) = weak.upgrade() {
                    me.toggle_search(true);
                }
            }));
        }
        let menu_btn = me.menu_button.clone();
        menu_btn.update_property(&[gtk::accessible::Property::Label(t("More"))]);
        bar.pack_end(&menu_btn);
        me.setup_actions(&menu_btn);

        // The view: where you were, how it fits, its colours.
        let (fit, zoom, rot, single) = match &rec {
            Some(r) if !r.fit.is_empty() => (if r.fit == "page" { Fit::Page } else { Fit::Width }, r.zoom, r.rotation, r.scroll.as_deref().unwrap_or(&s.scroll) == "single"),
            // A picture shows whole, in the middle.
            _ if kind == Kind::Image => (Fit::Page, 1.0, 0, true),
            _ => (if s.fit == "page" { Fit::Page } else { Fit::Width }, 1.0, 0, s.scroll == "single"),
        };
        let start = page.or(rec.as_ref().map(|r| r.page)).unwrap_or(0).min(n.saturating_sub(1));
        {
            // Set before the first layout.
            view.set_marks(|_| {});
        }
        view.set_doc(l.render, start, None);
        {
            // Applied without moving: the first layout goes to [start].
            view.set_zoom(fit, zoom);
            if rot != 0 {
                view.set_rotation(rot);
            }
            if single {
                view.set_single(true);
                view.go_to(start, None, None);
            }
        }
        me.apply_colours();
        crate::theme::on_change({
            let weak = Rc::downgrade(&me);
            move || {
                if let Some(me) = weak.upgrade() {
                    me.apply_colours();
                }
            }
        });
        me.wire_view();
        me.wire_search();
        me.wire_handle(&handle_area);
        me.wire_selection_bar(&sel_box);
        // (Large text: the buttons stand below each other when there is no room beside.)
        crate::ui::fit::row(&sel_box);
        me.wire_keys();
        {
            let weak = Rc::downgrade(&me);
            pill_btn.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.go_to_dialog();
                }
            });
            let weak = Rc::downgrade(&me);
            exit_btn.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.present(false);
                }
            });
        }
        // Leaving the reader: save, let go of the screen-on request.
        {
            let weak = Rc::downgrade(&me);
            np.connect_hidden(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.save_state();
                    me.keep_awake(false);
                    // "Back" belongs to this page.
                    if let Some(said) = me.jumped.take() {
                        said.dismiss();
                    }
                    if me.presenting.get() {
                        me.present(false);
                    }
                }
            });
            let weak = Rc::downgrade(&me);
            np.connect_shown(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.keep_awake(true);
                }
            });
            // The page owns the reader: when the page goes, the reader, its workers and its
            // pictures go with it (see Drop).
            unsafe { np.set_data("docctrl-reader", me.clone()) };
        }
        me.keep_awake(true);
        // The first page's picture for Recent.
        me.make_thumbnail();
        recents::update(uri, |r| {
            r.name = name.to_string();
            r.kind = kind.name().to_string();
            r.pages = n;
            r.opened = crate::data::paths::now_ms();
        });
        crate::events::emit(crate::events::Event::Recents);
        // The keyring hasn't answered yet: what was kept of this document comes later, and with it its place and its look.
        if rec.is_none() && recents::locked() {
            me.late.set(Some((fit, zoom, rot)));
            let weak = Rc::downgrade(&me);
            crate::events::on(crate::events::Event::Recents, &me.view, move || {
                if let Some(me) = weak.upgrade().filter(|me| me.late.get().is_some() && !recents::locked()) {
                    me.late.set(None);
                    me.kept_came(page.is_none());
                }
            });
        }
        me.page_changed(start);
        me.show_pill();
        // For checks on a device: DOCCTRL_READER=search:<text>|outline|pages|props|present|night|sepia|goto:<n>|select|form:<n>.
        if let Ok(v) = hook!("DOCCTRL_READER") {
            unsafe { std::env::remove_var("DOCCTRL_READER") };
            let weak = Rc::downgrade(&me);
            glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                if let Some(me) = weak.upgrade() {
                    for step in v.split(',') {
                        me.test_step(step);
                    }
                }
            });
        }
    }

    fn test_step(self: &Rc<Self>, step: &str) {
        let (k, arg) = step.split_once(':').unwrap_or((step, ""));
        debug!("test step {k} {arg}: page {}, infos {:?}, texts {:?}", self.view.current_page(), self.infos.borrow().keys().collect::<Vec<_>>(), self.texts.borrow().keys().collect::<Vec<_>>());
        match k {
            "search" => {
                self.toggle_search(true);
                self.search_entry.set_text(arg);
                self.start_search();
            }
            "outline" => crate::ui::outline::open(self),
            "bookmarks" => {
                self.add_bookmark_named(&f("Page {n}", &[("n", &(self.view.current_page() + 1))]));
                crate::ui::outline::open(self);
            }
            "pages" => crate::ui::pages::open(self),
            "props" => crate::ui::props::open(self),
            "present" => self.present(true),
            "night" | "sepia" | "normal" => self.set_colours_key(k),
            "goto" => {
                if let Ok(n) = arg.parse::<usize>() {
                    self.view.go_to(n.saturating_sub(1), None, None);
                }
            }
            "zoom" => {
                if let Ok(z) = arg.parse::<f64>() {
                    let (w, h) = (self.view.width() as f64, self.view.height() as f64);
                    self.view.zoom_at(z, w / 2.0, h / 3.0);
                }
            }
            "rotate" => self.rotate(),
            "single" => self.set_single(true),
            "select" => {
                let w = self.view.width() as f64;
                let weak = Rc::downgrade(self);
                // Select the word at a third of the way down the screen, once the text is there.
                self.select_at(w / 2.0, self.view.height() as f64 / 4.0, true);
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    if let Some(me) = weak.upgrade() {
                        me.select_at(w / 2.0, me.view.height() as f64 / 4.0, true);
                    }
                });
            }
            "link" => {
                // Follow the first link on the current page.
                let p = self.view.current_page();
                let pick = |l: &&pdf::Link| match arg {
                    "web" => matches!(l.target, Target::Uri(_)),
                    "script" => matches!(l.target, Target::Script),
                    _ => matches!(l.target, Target::Page { .. } | Target::Named(_)),
                };
                if let Some(l) = self.infos.borrow().get(&p).and_then(|i| i.links.iter().find(pick).cloned()) {
                    let me = self.clone();
                    glib::idle_add_local_once(move || me.follow(&l.target));
                }
            }
            "form" => {
                let p = self.view.current_page();
                let idx: usize = arg.parse().unwrap_or(0);
                if let Some(fl) = self.infos.borrow().get(&p).and_then(|i| i.fields.get(idx).cloned()) {
                    let me = self.clone();
                    glib::idle_add_local_once(move || crate::ui::forms::edit(&me, p, &fl));
                }
            }
            "chrome" => self.toggle_chrome(),
            "menu" => self.menu_button.popup(),
            "back" => self.leave(),
            "openwith" => crate::ui::actions::open_with(&self.win, &self.path),
            // Taps the first note (or form field) of the page, where it is on the screen.
            "tapnote" | "tapfield" => {
                let p = self.view.current_page();
                let area = self.infos.borrow().get(&p).and_then(|i| if k == "tapnote" { i.notes.iter().find(|n| n.kind == "Text").map(|n| n.area) } else { i.fields.first().map(|f| f.area) });
                if let Some(a) = area {
                    let (x, y) = self.view.to_widget(p, (a.x1 + a.x2) / 2.0, (a.y1 + a.y2) / 2.0);
                    self.tapped(x, y);
                }
            }
            // A tap or double-tap at x/y (fractions of the view).
            "tap" | "dtap" => {
                let (fx, fy) = arg.split_once('/').and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?))).unwrap_or((0.5, 0.5));
                let (x, y) = (fx * self.view.width() as f64, fy * self.view.height() as f64);
                if k == "tap" { self.tapped(x, y) } else { self.view.double_tap(x, y) }
            }
            // Flies through the whole document in [arg] seconds and logs how smooth it was.
            "fly" => {
                let secs: u32 = arg.parse().unwrap_or(8);
                let a = self.sc.vadjustment();
                let (from, to) = (a.value(), a.upper() - a.page_size());
                let a2 = a.clone();
                let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(from + (to - from) * v));
                let anim = adw::TimedAnimation::new(&self.view, 0.0, 1.0, secs * 1000, target);
                anim.set_easing(adw::Easing::Linear);
                let stats = Rc::new(Cell::new((0i64, 0i64, 0u32, 0u32)));
                let st2 = stats.clone();
                self.view.add_tick_callback(move |_, clock| {
                    let now = clock.frame_time();
                    let (last, worst, frames, slow) = st2.get();
                    let gap = if last == 0 { 0 } else { now - last };
                    st2.set((now, worst.max(gap), frames + 1, slow + (gap > 34_000) as u32));
                    glib::ControlFlow::Continue
                });
                let t0 = glib::monotonic_time();
                anim.connect_done(move |_| {
                    let (_, worst, frames, slow) = stats.get();
                    eprintln!("docctrl: fly: {frames} frames in {} ms, worst gap {} ms, {slow} frames over 34 ms", (glib::monotonic_time() - t0) / 1000, worst / 1000);
                });
                anim.play();
            }
            _ => {}
        }
    }

    // ---------- Accessors for the sheets ----------

    pub fn window(&self) -> &Window {
        &self.win
    }
    pub fn view(&self) -> &DocView {
        &self.view
    }
    pub fn render(&self) -> &Rc<Render> {
        &self.render
    }
    pub fn info(&self) -> Option<&Info> {
        self.info.as_ref()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn sizes(&self) -> &[(f64, f64)] {
        &self.sizes
    }
    pub fn protected(&self) -> bool {
        self.protected
    }
    pub fn pages(&self) -> usize {
        self.sizes.len()
    }

    /// "12" or, with page labels, "xii".
    pub fn page_label(&self, p: usize) -> String {
        self.labels.as_ref().and_then(|l| l.get(p).cloned()).unwrap_or_else(|| (p + 1).to_string())
    }

    // ---------- Pages ----------

    fn page_changed(self: &Rc<Self>, p: usize) {
        let n = self.pages();
        let text = match &self.labels {
            _ if self.kind == Kind::Image => {
                let (w, h) = self.sizes[0];
                format!("{} × {} px", w as i64, h as i64)
            }
            Some(l) if l.get(p).is_some_and(|x| *x != (p + 1).to_string()) => f("Page {label} ({n} of {total})", &[("label", &l[p]), ("n", &(p + 1)), ("total", &n)]),
            _ => f("Page {n} of {total}", &[("n", &(p + 1)), ("total", &n)]),
        };
        self.subtitle.set_label(&text);
        self.pill.set_label(&format!("{} / {}", self.page_label(p), n));
        self.fetch_visible();
        self.save_soon();
    }

    /// Links, notes and form fields (and the text, for selecting) of the pages in view.
    fn fetch_visible(self: &Rc<Self>) {
        let Some(info) = self.info.clone() else { return };
        let p = self.view.current_page();
        let n = self.pages();
        for q in p.saturating_sub(1)..(p + 3).min(n) {
            if self.infos_asked.borrow_mut().insert(q) {
                let (info, weak) = (info.clone(), Rc::downgrade(self));
                rt::spawn_local(async move {
                    if let Some(pi) = info.page_info(q).await {
                        if let Some(me) = weak.upgrade() {
                            me.got_info(q, pi);
                        }
                    }
                });
            }
            if self.texts_asked.borrow_mut().insert(q) {
                let (info, weak) = (info.clone(), Rc::downgrade(self));
                rt::spawn_local(async move {
                    if let Some(tx) = info.text(q).await {
                        if let Some(me) = weak.upgrade() {
                            me.texts.borrow_mut().insert(q, Rc::new(tx));
                        }
                    }
                });
            }
        }
    }

    fn got_info(&self, page: usize, pi: PageInfo) {
        let fill: Vec<Rect> = pi.fields.iter().filter(|f| !f.read_only && fillable(&f.kind)).map(|f| f.area).collect();
        self.infos.borrow_mut().insert(page, Rc::new(pi));
        self.view.set_marks(|m| {
            if fill.is_empty() {
                m.fields.remove(&page);
            } else {
                m.fields.insert(page, fill);
            }
        });
    }

    /// Forgets what was read about the pages (after a form field changed).
    pub fn refresh_infos(self: &Rc<Self>) {
        self.infos_asked.borrow_mut().clear();
        self.fetch_visible();
    }

    pub fn page_info(&self, p: usize) -> Option<Rc<PageInfo>> {
        self.infos.borrow().get(&p).cloned()
    }

    pub fn go_to(&self, page: usize) {
        self.view.go_to(page, None, None);
    }

    fn wire_view(self: &Rc<Self>) {
        let cb = self.view.callbacks();
        let weak = Rc::downgrade(self);
        cb.page.replace(Some(Rc::new(move |p| {
            if let Some(me) = weak.upgrade() {
                me.page_changed(p);
            }
        })));
        let weak = Rc::downgrade(self);
        cb.tap.replace(Some(Rc::new(move |x, y| {
            if let Some(me) = weak.upgrade() {
                me.tapped(x, y);
            }
        })));
        let weak = Rc::downgrade(self);
        cb.long_press.replace(Some(Rc::new(move |x, y| weak.upgrade().is_some_and(|me| me.select_at(x, y, true)))));
        let weak = Rc::downgrade(self);
        cb.drag_begin.replace(Some(Rc::new(move |x, y, mouse| weak.upgrade().is_some_and(|me| me.drag_begin(x, y, mouse)))));
        let weak = Rc::downgrade(self);
        cb.drag_update.replace(Some(Rc::new(move |x, y| {
            if let Some(me) = weak.upgrade() {
                me.drag_to(x, y);
            }
        })));
        let weak = Rc::downgrade(self);
        cb.drag_end.replace(Some(Rc::new(move |click| {
            if let Some(me) = weak.upgrade() {
                if click && me.sel.borrow().as_ref().is_some_and(|s| s.anchor == s.focus) {
                    // Only a click on text, not a selection of one letter: the tap that follows opens a link or a field.
                    me.sel.replace(None);
                }
                me.update_selection_marks();
            }
        })));
        let weak = Rc::downgrade(self);
        cb.zoomed.replace(Some(Rc::new(move || {
            if let Some(me) = weak.upgrade() {
                me.save_soon();
            }
        })));
        // Scrolling shows the page number and the fast scroller for a moment.
        let weak = Rc::downgrade(self);
        self.sc.vadjustment().connect_value_changed(move |_| {
            if let Some(me) = weak.upgrade() {
                me.show_pill();
                me.place_handle();
            }
        });
    }

    fn show_pill(self: &Rc<Self>) {
        if self.presenting.get() {
            return;
        }
        self.pill_rev.set_reveal_child(true);
        let long = self.pages() > 12;
        self.handle_rev.set_reveal_child(long);
        if let Some(id) = self.pill_timer.take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1800), move || {
            if let Some(me) = weak.upgrade() {
                me.pill_timer.take();
                if !me.handle.has_css_class("dragging") {
                    // The page number stays while the bars show; the fast scroller goes.
                    me.pill_rev.set_reveal_child(me.chrome.get() && !me.presenting.get());
                    me.handle_rev.set_reveal_child(false);
                }
            }
        });
        self.pill_timer.replace(Some(id));
    }

    fn place_handle(&self) {
        let a = self.sc.vadjustment();
        let range = (a.upper() - a.page_size()).max(1.0);
        let frac = (a.value() / range).clamp(0.0, 1.0);
        let h = self.sc.height() as f64;
        let top = 8.0 + frac * (h - 56.0 - 96.0).max(0.0);
        self.handle.set_margin_top(top as i32);
    }

    /// The fast scroller: drag the handle on the right to fly through a long document.
    fn wire_handle(self: &Rc<Self>, area: &gtk::Box) {
        let drag = gtk::GestureDrag::new();
        let start = Rc::new(Cell::new(0.0));
        let (st, weak) = (start.clone(), Rc::downgrade(self));
        drag.connect_drag_begin(move |g, _, y| {
            let Some(me) = weak.upgrade() else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            st.set(y);
            me.handle.add_css_class("dragging");
            me.jump_fraction(y);
        });
        let (st, weak) = (start.clone(), Rc::downgrade(self));
        drag.connect_drag_update(move |_, _, dy| {
            if let Some(me) = weak.upgrade() {
                me.jump_fraction(st.get() + dy);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(me) = weak.upgrade() {
                me.handle.remove_css_class("dragging");
                me.show_pill();
            }
        });
        area.add_controller(drag);
    }

    fn jump_fraction(self: &Rc<Self>, y: f64) {
        let h = self.sc.height() as f64;
        let frac = ((y - 8.0 - 28.0) / (h - 56.0 - 96.0).max(1.0)).clamp(0.0, 1.0);
        let a = self.sc.vadjustment();
        a.set_value(frac * (a.upper() - a.page_size()));
        self.show_pill();
    }

    fn toggle_chrome(self: &Rc<Self>) {
        let on = !self.chrome.get();
        self.chrome.set(on);
        self.tv.set_reveal_top_bars(on);
        self.pill_rev.set_reveal_child(on);
    }

    // ---------- Taps, links, notes, fields ----------

    fn tapped(self: &Rc<Self>, x: f64, y: f64) {
        if self.sel.borrow().is_some() {
            self.clear_selection();
            return;
        }
        if let Some((p, px, py)) = self.view.hit(x, y) {
            if let Some(pi) = self.page_info(p) {
                if let Some(fl) = pi.fields.iter().find(|f| f.area.grow(2.0).contains(px, py) && fillable(&f.kind)) {
                    if fl.read_only {
                        self.win.toast(t("This field can't be changed"));
                    } else {
                        crate::ui::forms::edit(self, p, fl);
                    }
                    return;
                }
                if let Some(l) = pi.links.iter().find(|l| l.area.grow(3.0).contains(px, py)) {
                    let target = l.target.clone();
                    self.follow(&target);
                    return;
                }
                if let Some(n) = pi.notes.iter().find(|n| n.area.grow(2.0).contains(px, py) && matches!(n.kind, "Text" | "FreeText" | "FileAttachment" | "Sound" | "Highlight" | "Underline" | "Squiggly" | "StrikeOut" | "Caret" | "Stamp" | "Ink" | "Square" | "Circle" | "Line" | "Polygon" | "PolyLine")) {
                    crate::ui::outline::show_note(self, n);
                    return;
                }
            }
        }
        if self.presenting.get() {
            self.exit_rev.set_reveal_child(true);
            let er = self.exit_rev.clone();
            glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || er.set_reveal_child(false));
            if x < self.view.width() as f64 / 3.0 { self.view.prev_page() } else { self.view.next_page() }
            return;
        }
        self.toggle_chrome();
    }

    /// Follows a link: pages inside the document at once, web addresses after asking. Programs
    /// and scripts are never started; links to other files aren't followed.
    pub fn follow(self: &Rc<Self>, target: &Target) {
        debug!("follow {target:?}");
        match target {
            Target::Page { page, top, left } => self.jump(*page, *top, *left),
            Target::Named(name) => {
                let Some(info) = self.info.clone() else { return };
                let (name, weak) = (name.clone(), Rc::downgrade(self));
                rt::spawn_local(async move {
                    let t = info.find_dest(&name).await;
                    if let (Some(me), Target::Page { page, top, left }) = (weak.upgrade(), t) {
                        me.jump(page, top, left);
                    }
                });
            }
            Target::Uri(uri) => {
                let u = uri.clone();
                let w = self.win.clone();
                let d = adw::AlertDialog::new(Some(t("Open this link?")), Some(&f("The document links to:\n{uri}\n\nIt opens in your browser, outside DocCtrl.", &[("uri", &uri)])));
                d.add_responses(&[("cancel", t("Cancel")), ("copy", t("Copy link")), ("ok", t("Open"))]);
                d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
                d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
                d.set_default_response(Some("cancel"));
                d.connect_response(None, move |_, r| match r {
                    "ok" => {
                        if !crate::sandbox::open_uri(&u) {
                            w.toast(t("Couldn't open the link"));
                        } else {
                            crate::data::lock::expect_return();
                        }
                    }
                    "copy" => {
                        w.widget().clipboard().set_text(&u);
                        w.toast(t("Link copied"));
                    }
                    _ => {}
                });
                d.present(Some(self.win.widget()));
                auto_respond(&d);
            }
            Target::Remote(file) => self.win.toast(&f("This link opens another file ({file}). DocCtrl doesn't follow links to other files.", &[("file", &file)])),
            Target::Launch(_) => self.win.toast(t("This link would start a program. DocCtrl never does that.")),
            Target::Script => self.win.toast(t("This link runs a script. DocCtrl never runs scripts in documents.")),
            Target::Action(a) => match a.as_str() {
                "NextPage" => self.view.next_page(),
                "PrevPage" => self.view.prev_page(),
                "FirstPage" => self.view.go_to(0, None, None),
                "LastPage" => self.view.go_to(self.pages().saturating_sub(1), None, None),
                "GoBack" | "GoForward" => self.jump_back(),
                "Find" => self.toggle_search(true),
                "Print" => crate::ui::print::print(self),
                _ => {}
            },
            Target::None => {}
        }
    }

    /// A jump inside the document, with "Back" to where you were.
    fn jump(self: &Rc<Self>, page: usize, top: Option<f64>, left: Option<f64>) {
        let from = self.view.spot();
        self.view.go_to(page, top, left);
        self.back_to.set(from);
        let weak = Rc::downgrade(self);
        let said = self.win.toast_action(&f("Went to page {page}", &[("page", &self.page_label(page))]), t("Back"), move || {
            if let Some(me) = weak.upgrade() {
                me.jump_back();
            }
        });
        // Only the last jump can be undone: its message doesn't wait behind the one before.
        if let Some(old) = self.jumped.replace(Some(said)) {
            old.dismiss();
        }
    }

    fn jump_back(&self) {
        if let Some(spot) = self.back_to.take() {
            self.view.go_to_spot(spot);
        }
    }

    // ---------- Selecting text ----------

    /// Starts selecting at a point ([word]: the whole word). True when on a page with text.
    fn select_at(self: &Rc<Self>, x: f64, y: f64, word: bool) -> bool {
        if self.info.is_none() || self.presenting.get() {
            return false;
        }
        let hit = self.view.hit(x, y);
        debug!("select at {x},{y}: {hit:?}");
        let Some((p, px, py)) = hit else { return false };
        let text = self.texts.borrow().get(&p).cloned();
        let Some(text) = text else {
            // Not read yet: read it, then select.
            if let Some(info) = self.info.clone() {
                let weak = Rc::downgrade(self);
                rt::spawn_local(async move {
                    if let Some(tx) = info.text(p).await {
                        if let Some(me) = weak.upgrade() {
                            me.texts.borrow_mut().insert(p, Rc::new(tx));
                            // (The mouse button may be up again.)
                            if word || me.view.selecting() {
                                me.select_at(x, y, word);
                            }
                        }
                    }
                });
            }
            return true;
        };
        if text.chars.is_empty() {
            // (Only for a long press: every click of a mouse comes here too, also one on a form field.)
            if word {
                self.win.toast(t("There's no text on this page to select (it may be a scan)"));
            }
            return word;
        }
        let Some(i) = nearest_char(&text, px, py, 14.0) else { return false };
        let (a, b) = if word { word_at(&text.chars, i) } else { (i, i) };
        self.sel.replace(Some(Sel { page: p, anchor: a, focus: b, text, moving_start: false }));
        self.update_selection_marks();
        true
    }

    fn drag_begin(self: &Rc<Self>, x: f64, y: f64, mouse: bool) -> bool {
        // A handle of the selection?
        let handles = self.view.state().marks.handles;
        if let (Some((p, h1, h2)), Some(sel)) = (handles, self.sel.borrow_mut().as_mut()) {
            let (ax, ay) = self.view.to_widget(p, h1.0, h1.1);
            let (bx, by) = self.view.to_widget(p, h2.0, h2.1);
            let d1 = ((ax - x).powi(2) + (ay + 8.0 - y).powi(2)).sqrt();
            let d2 = ((bx - x).powi(2) + (by + 8.0 - y).powi(2)).sqrt();
            if d1.min(d2) < 30.0 {
                sel.moving_start = d1 < d2;
                // The end being moved becomes the focus.
                let (lo, hi) = (sel.anchor.min(sel.focus), sel.anchor.max(sel.focus));
                if sel.moving_start {
                    sel.anchor = hi;
                    sel.focus = lo;
                } else {
                    sel.anchor = lo;
                    sel.focus = hi;
                }
                return true;
            }
        }
        if mouse {
            self.clear_selection();
            return self.select_at(x, y, false);
        }
        false
    }

    fn drag_to(&self, x: f64, y: f64) {
        let mut s = self.sel.borrow_mut();
        let Some(sel) = s.as_mut() else { return };
        let Some((i, rx, ry)) = self.view.to_doc(x, y) else { return };
        if i != sel.page {
            return;
        }
        let size = self.sizes[i];
        let (px, py) = crate::ui::docview::unrotp(size, self.view.state().rot, rx, ry);
        if let Some(c) = nearest_char(&sel.text, px, py, 40.0) {
            sel.focus = c;
        }
        drop(s);
        self.update_selection_marks();
    }

    fn update_selection_marks(&self) {
        // Worked out first, so no borrow is held while the view and the bar react.
        let marks = self.sel.borrow().as_ref().map(|sel| {
            let (lo, hi) = (sel.anchor.min(sel.focus), sel.anchor.max(sel.focus));
            let rects = line_rects(&sel.text, lo, hi);
            let first = sel.text.rects.get(lo).copied().unwrap_or_default();
            let last = sel.text.rects.get(hi).copied().unwrap_or_default();
            (sel.page, rects, (first.x1, first.y2), (last.x2, last.y2))
        });
        let Some((page, rects, h1, h2)) = marks else {
            self.view.set_marks(|m| {
                m.selection = None;
                m.handles = None;
            });
            self.sel_bar.set_reveal_child(false);
            return;
        };
        self.view.set_marks(|m| {
            m.selection = Some((page, rects));
            m.handles = Some((page, h1, h2));
        });
        self.sel_bar.set_reveal_child(true);
    }

    pub fn selected_text(&self) -> Option<String> {
        let s = self.sel.borrow();
        let sel = s.as_ref()?;
        let (lo, hi) = (sel.anchor.min(sel.focus), sel.anchor.max(sel.focus));
        let t: String = sel.text.chars.get(lo..=hi.min(sel.text.chars.len().saturating_sub(1)))?.iter().collect();
        Some(t.trim().to_string())
    }

    fn clear_selection(&self) {
        self.sel.replace(None);
        self.update_selection_marks();
    }

    fn copy_selection(&self) {
        if let Some(text) = self.selected_text().filter(|s| !s.is_empty()) {
            self.win.widget().clipboard().set_text(&text);
            self.win.toast(t("Copied"));
        }
        self.clear_selection();
    }

    fn select_page(self: &Rc<Self>) {
        let p = self.sel.borrow().as_ref().map(|s| s.page).unwrap_or_else(|| self.view.current_page());
        let Some(text) = self.texts.borrow().get(&p).cloned() else { return };
        if text.chars.is_empty() {
            return;
        }
        let n = text.chars.len();
        self.sel.replace(Some(Sel { page: p, anchor: 0, focus: n - 1, text, moving_start: false }));
        self.update_selection_marks();
    }

    fn wire_selection_bar(self: &Rc<Self>, b: &gtk::Box) {
        let weak = Rc::downgrade(self);
        let copy = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("edit-copy-symbolic").label(t("Copy")).build()).css_classes(["flat", "sel-button"]).build();
        copy.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.copy_selection();
            }
        });
        let weak = Rc::downgrade(self);
        let all = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("edit-select-all-symbolic").label(t("Whole page")).build()).css_classes(["flat", "sel-button"]).build();
        all.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.select_page();
            }
        });
        let weak = Rc::downgrade(self);
        let close = gtk::Button::builder().icon_name("window-close-symbolic").css_classes(["flat", "circular"]).tooltip_text(t("Cancel")).build();
        close.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.clear_selection();
            }
        });
        b.append(&copy);
        b.append(&all);
        b.append(&close);
    }

    // ---------- Search ----------

    pub fn toggle_search(self: &Rc<Self>, on: bool) {
        if self.info.is_none() {
            return;
        }
        if on && !self.chrome.get() {
            self.toggle_chrome();
        }
        self.search_rev.set_reveal_child(on);
        if on {
            self.search_entry.grab_focus();
        } else {
            if let Some(i) = &self.info {
                i.stop_search();
            }
            self.search.replace(Search::default());
            self.search_entry.set_text("");
            self.search_count.set_label("");
            self.view.set_marks(|m| {
                m.hits.clear();
                m.current = None;
            });
            self.view.grab_focus();
        }
    }

    fn wire_search(self: &Rc<Self>) {
        let strip = self.search_count.parent().and_downcast::<gtk::Box>().expect("search strip");
        let weak = Rc::downgrade(self);
        let up = square_button("go-up-symbolic", t("Previous match"), move || {
            if let Some(me) = weak.upgrade() {
                me.next_hit(false);
            }
        });
        up.add_css_class("small");
        let weak = Rc::downgrade(self);
        let down = square_button("go-down-symbolic", t("Next match"), move || {
            if let Some(me) = weak.upgrade() {
                me.next_hit(true);
            }
        });
        down.add_css_class("small");
        let weak = Rc::downgrade(self);
        let close = square_button("window-close-symbolic", t("Close search"), move || {
            if let Some(me) = weak.upgrade() {
                me.toggle_search(false);
            }
        });
        close.add_css_class("small");
        strip.append(&up);
        strip.append(&down);
        strip.append(&close);
        let weak = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |_| {
            let Some(me) = weak.upgrade() else { return };
            if let Some(id) = me.search_timer.take() {
                id.remove();
            }
            let w2 = Rc::downgrade(&me);
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(450), move || {
                if let Some(me) = w2.upgrade() {
                    me.search_timer.take();
                    me.start_search();
                }
            });
            me.search_timer.replace(Some(id));
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_activate(move |_| {
            let Some(me) = weak.upgrade() else { return };
            let same = me.search.borrow().query == me.search_entry.text().trim();
            if same { me.next_hit(true) } else { me.start_search() }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_stop_search(move |_| {
            if let Some(me) = weak.upgrade() {
                me.toggle_search(false);
            }
        });
    }

    fn start_search(self: &Rc<Self>) {
        let Some(info) = self.info.clone() else { return };
        let q = self.search_entry.text().trim().to_string();
        if q == self.search.borrow().query {
            return;
        }
        self.search.replace(Search { query: q.clone(), ..Search::default() });
        self.view.set_marks(|m| {
            m.hits.clear();
            m.current = None;
        });
        if q.chars().count() < 2 {
            info.stop_search();
            self.search_count.set_label("");
            return;
        }
        self.search_count.set_label(t("Searching…"));
        let rx = info.search(&q, pdf::FIND_IGNORE_DIACRITICS | pdf::FIND_MULTILINE, self.view.current_page());
        let weak = Rc::downgrade(self);
        rt::spawn_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(me) = weak.upgrade() else { return };
                if me.search.borrow().query != q {
                    return;
                }
                match msg {
                    pdf::SearchMsg::Hits(p, rects) => {
                        let first = me.search.borrow().current.is_none();
                        me.search.borrow_mut().hits.insert(p, rects.clone());
                        me.view.set_marks(|m| {
                            m.hits.insert(p, rects);
                        });
                        if first {
                            me.search.borrow_mut().current = Some((p, 0));
                            me.show_hit();
                        }
                        me.update_count();
                    }
                    pdf::SearchMsg::Progress(n) => {
                        me.search.borrow_mut().searched = n;
                        me.update_count();
                    }
                    pdf::SearchMsg::Done => {
                        me.search.borrow_mut().done = true;
                        me.update_count();
                        return;
                    }
                }
            }
        });
    }

    fn update_count(&self) {
        let s = self.search.borrow();
        let total: usize = s.hits.values().map(|v| v.len()).sum();
        let text = if total == 0 {
            if s.done { t("No matches").to_string() } else { f("Searching… {n}%", &[("n", &(s.searched * 100 / self.pages().max(1)))]) }
        } else {
            let idx = s.current.map(|(p, i)| s.hits.range(..p).map(|(_, v)| v.len()).sum::<usize>() + i + 1).unwrap_or(0);
            if s.done { f("{n} of {total}", &[("n", &idx), ("total", &total)]) } else { f("{n} of {total}+", &[("n", &idx), ("total", &total)]) }
        };
        self.search_count.set_label(&text);
    }

    fn next_hit(&self, forward: bool) {
        {
            let mut s = self.search.borrow_mut();
            if s.hits.is_empty() {
                return;
            }
            let all: Vec<(usize, usize)> = s.hits.iter().flat_map(|(p, v)| (0..v.len()).map(move |i| (*p, i))).collect();
            let pos = s.current.and_then(|c| all.iter().position(|x| *x == c)).unwrap_or(0);
            let n = all.len();
            let next = if forward { (pos + 1) % n } else { (pos + n - 1) % n };
            s.current = Some(all[next]);
        }
        self.show_hit();
        self.update_count();
    }

    fn show_hit(&self) {
        let cur = {
            let s = self.search.borrow();
            s.current.and_then(|(p, i)| s.hits.get(&p).and_then(|v| v.get(i)).map(|r| (p, *r)))
        };
        if let Some((p, r)) = cur {
            self.view.set_marks(|m| m.current = Some((p, r)));
            self.view.show_rect(p, &r);
        }
    }

    // ---------- Keys ----------

    fn wire_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(me) = weak.upgrade() else { return glib::Propagation::Proceed };
            if me.search_entry.has_focus() || me.search_entry.focus_child().is_some() {
                if key == gdk::Key::Escape {
                    me.toggle_search(false);
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Proceed;
            }
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let (w, h) = (me.view.width() as f64, me.view.height() as f64);
            match key {
                gdk::Key::f if ctrl => me.toggle_search(true),
                gdk::Key::c if ctrl => me.copy_selection(),
                gdk::Key::g | gdk::Key::l if ctrl => me.go_to_dialog(),
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add if ctrl => {
                    let z = me.view.state().zoom * 1.25;
                    me.view.animate_zoom(z, w / 2.0, h / 2.0);
                }
                gdk::Key::minus | gdk::Key::KP_Subtract if ctrl => {
                    let z = me.view.state().zoom / 1.25;
                    me.view.animate_zoom(z, w / 2.0, h / 2.0);
                }
                gdk::Key::_0 if ctrl => me.view.set_fit(Fit::Width),
                gdk::Key::F5 => me.present(!me.presenting.get()),
                gdk::Key::Escape => {
                    if me.presenting.get() {
                        me.present(false);
                    } else if me.sel.borrow().is_some() {
                        me.clear_selection();
                    } else if me.search_rev.reveals_child() {
                        me.toggle_search(false);
                    } else {
                        return glib::Propagation::Proceed;
                    }
                }
                gdk::Key::Page_Down | gdk::Key::space => me.view.screen(true),
                gdk::Key::Page_Up | gdk::Key::BackSpace => me.view.screen(false),
                gdk::Key::Right | gdk::Key::Down if me.presenting.get() || me.view.state().single => me.view.next_page(),
                gdk::Key::Left | gdk::Key::Up if me.presenting.get() || me.view.state().single => me.view.prev_page(),
                gdk::Key::Home => me.view.go_to(0, None, None),
                gdk::Key::End => me.view.go_to(me.pages().saturating_sub(1), None, None),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        if let Some(p) = self.page_widget.upgrade() {
            p.add_controller(keys);
        }
    }

    // ---------- The menu ----------

    fn setup_actions(self: &Rc<Self>, button: &gtk::MenuButton) {
        let a = &self.actions;
        let add = |name: &str, f: Box<dyn Fn(&Rc<Reader>)>| {
            let act = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            act.connect_activate(move |_, _| {
                if let Some(me) = weak.upgrade() {
                    f(&me);
                }
            });
            a.add_action(&act);
        };
        add("contents", Box::new(|me| crate::ui::outline::open(me)));
        add("pages", Box::new(|me| crate::ui::pages::open(me)));
        add("goto", Box::new(|me| me.go_to_dialog()));
        add("bookmark", Box::new(|me| me.toggle_bookmark()));
        add("rotate", Box::new(|me| me.rotate()));
        add("present", Box::new(|me| me.present(true)));
        add("find", Box::new(|me| me.toggle_search(true)));
        add("props", Box::new(|me| crate::ui::props::open(me)));
        add("openwith", Box::new(|me| crate::ui::actions::open_with(&me.win, &me.path)));
        add("save", Box::new(|me| me.save_copy()));
        add("print", Box::new(|me| crate::ui::print::print(me)));
        // Fit, colours and scrolling are choices.
        let fit = gio::SimpleAction::new_stateful("fit", Some(glib::VariantTy::STRING), &(if self.view.state().fit == Fit::Page { "page" } else { "width" }).to_variant());
        let weak = Rc::downgrade(self);
        fit.connect_activate(move |act, v| {
            let (Some(me), Some(v)) = (weak.upgrade(), v.and_then(|v| v.str().map(|s| s.to_string()))) else { return };
            act.set_state(&v.to_variant());
            me.view.set_fit(if v == "page" { Fit::Page } else { Fit::Width });
            me.save_soon();
        });
        a.add_action(&fit);
        let colours = gio::SimpleAction::new_stateful("colours", Some(glib::VariantTy::STRING), &self.colours_key.borrow().to_variant());
        let weak = Rc::downgrade(self);
        colours.connect_activate(move |act, v| {
            let (Some(me), Some(v)) = (weak.upgrade(), v.and_then(|v| v.str().map(|s| s.to_string()))) else { return };
            act.set_state(&v.to_variant());
            me.set_colours_key(&v);
        });
        a.add_action(&colours);
        let single = gio::SimpleAction::new_stateful("single", None, &self.view.state().single.to_variant());
        let weak = Rc::downgrade(self);
        single.connect_activate(move |act, _| {
            let Some(me) = weak.upgrade() else { return };
            let on = !act.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
            act.set_state(&on.to_variant());
            me.set_single(on);
        });
        a.add_action(&single);

        let menu = gio::Menu::new();
        let nav = gio::Menu::new();
        if self.info.is_some() {
            nav.append(Some(t("Contents and bookmarks")), Some("doc.contents"));
        } else {
            nav.append(Some(t("Bookmarks")), Some("doc.contents"));
        }
        nav.append(Some(t("All pages")), Some("doc.pages"));
        nav.append(Some(t("Go to page…")), Some("doc.goto"));
        nav.append(Some(t("Bookmark this page")), Some("doc.bookmark"));
        menu.append_section(None, &nav);
        let view = gio::Menu::new();
        view.append(Some(t("Fit width")), Some("doc.fit::width"));
        view.append(Some(t("Fit page")), Some("doc.fit::page"));
        view.append(Some(t("Page by page")), Some("doc.single"));
        view.append(Some(t("Rotate")), Some("doc.rotate"));
        menu.append_section(None, &view);
        let col = gio::Menu::new();
        col.append(Some(t("Normal colours")), Some("doc.colours::normal"));
        col.append(Some(t("Night")), Some("doc.colours::night"));
        col.append(Some(t("Sepia")), Some("doc.colours::sepia"));
        col.append(Some(t("Night when the app is dark")), Some("doc.colours::auto"));
        menu.append_submenu(Some(t("Page colours")), &col);
        let more = gio::Menu::new();
        more.append(Some(t("Present")), Some("doc.present"));
        more.append(Some(t("Open with…")), Some("doc.openwith"));
        more.append(Some(t("Save a copy…")), Some("doc.save"));
        let print_item = gio::MenuItem::new(Some(t("Print…")), Some("doc.print"));
        more.append(Some(t("Document properties")), Some("doc.props"));
        menu.append_section(None, &more);
        // On the button itself: from the page around it the menu doesn't find them, and every line is grey.
        button.insert_action_group("doc", Some(&self.actions));
        button.set_menu_model(Some(&menu));
        // Print shows only when the phone has a printer (GTK finds one).
        if self.kind == Kind::Pdf {
            let (tx, rx) = async_channel::bounded::<bool>(1);
            gtk::enumerate_printers(
                move |p| {
                    if !p.is_virtual() {
                        let _ = tx.try_send(true);
                        return false;
                    }
                    true
                },
                false,
            );
            let more = more.clone();
            glib::spawn_future_local(async move {
                if let Ok(true) = rx.recv().await {
                    more.insert_item(2, &print_item);
                }
            });
        }
    }

    pub fn bookmarks(&self) -> Vec<recents::Bookmark> {
        let mut v = recents::get(&self.uri).map(|r| r.bookmarks).unwrap_or_default();
        v.sort_by_key(|b| b.page);
        v
    }

    fn toggle_bookmark(self: &Rc<Self>) {
        if !crate::data::settings::load().remember_recents {
            self.win.toast(t("Bookmarks are kept with recent documents, which are turned off in Settings"));
            return;
        }
        let p = self.view.current_page();
        if self.bookmarks().iter().any(|b| b.page == p) {
            self.remove_bookmark(p);
            self.win.toast(t("Bookmark removed"));
            return;
        }
        let weak = Rc::downgrade(self);
        crate::ui::actions::text_dialog(&self.win, t("Add bookmark"), None, &f("Page {n}", &[("n", &self.page_label(p))]), t("Name"), t("Add"), |s| !s.trim().is_empty(), move |name| {
            if let Some(me) = weak.upgrade() {
                me.add_bookmark_named(&name);
            }
        });
    }

    fn add_bookmark_named(&self, name: &str) {
        let p = self.view.current_page();
        recents::update(&self.uri, |r| {
            r.bookmarks.retain(|b| b.page != p);
            r.bookmarks.push(recents::Bookmark { page: p, title: name.trim().to_string(), created: crate::data::paths::now_ms() });
        });
        self.win.toast(bookmark_added());
    }

    pub fn remove_bookmark(&self, page: usize) {
        recents::update(&self.uri, |r| r.bookmarks.retain(|b| b.page != page));
    }

    pub fn go_to_dialog(self: &Rc<Self>) {
        let n = self.pages();
        let labels = self.labels.clone();
        let parse = move |s: &str| -> Option<usize> {
            let s = s.trim();
            if let Some(l) = &labels {
                if let Some(i) = l.iter().position(|x| x.eq_ignore_ascii_case(s)) {
                    return Some(i);
                }
            }
            s.parse::<usize>().ok().filter(|v| *v >= 1 && *v <= n).map(|v| v - 1)
        };
        let p2 = parse.clone();
        let weak = Rc::downgrade(self);
        let e = crate::ui::actions::text_dialog(&self.win, t("Go to page"), Some(&f("1 to {n}", &[("n", &n)])), "", t("Page"), t("Go"), move |s| p2(s).is_some(), move |s| {
            if let (Some(me), Some(p)) = (weak.upgrade(), parse(&s)) {
                me.view.go_to(p, None, None);
            }
        });
        e.set_input_purpose(gtk::InputPurpose::Digits);
        if self.labels.is_some() {
            e.set_input_purpose(gtk::InputPurpose::FreeForm);
        }
    }

    fn rotate(self: &Rc<Self>) {
        let r = (self.view.state().rot + 1) % 4;
        self.view.set_rotation(r);
        self.clear_selection();
        self.save_soon();
    }

    fn set_single(self: &Rc<Self>, on: bool) {
        self.view.set_single(on);
        if let Some(a) = self.actions.lookup_action("single").and_downcast::<gio::SimpleAction>() {
            a.set_state(&on.to_variant());
        }
        recents::update(&self.uri, |r| r.scroll = Some(if on { "single" } else { "continuous" }.into()));
    }

    fn set_colours_key(self: &Rc<Self>, k: &str) {
        self.colours_key.replace(k.to_string());
        if let Some(a) = self.actions.lookup_action("colours").and_downcast::<gio::SimpleAction>() {
            a.set_state(&k.to_variant());
        }
        self.apply_colours();
        recents::update(&self.uri, |r| r.colours = Some(k.to_string()));
    }

    fn apply_colours(&self) {
        let k = self.colours_key.borrow().clone();
        let c = match k.as_str() {
            "night" => Colours::Night,
            "sepia" => Colours::Sepia,
            "auto" if adw::StyleManager::default().is_dark() => Colours::Night,
            _ => Colours::Normal,
        };
        self.view.set_colours(c);
    }

    /// Presentation: full screen, one page at a time fitted to the screen, on black; tap the
    /// right two thirds (or swipe) for the next page, the left third to go back.
    fn present(self: &Rc<Self>, on: bool) {
        if on == self.presenting.get() {
            return;
        }
        self.presenting.set(on);
        let st = (self.view.state().single, self.view.state().fit, self.view.state().zoom);
        if on {
            self.before_present.set(st);
            self.clear_selection();
            self.toggle_search(false);
            self.win.widget().fullscreen();
            self.tv.set_reveal_top_bars(false);
            self.pill_rev.set_reveal_child(false);
            self.handle_rev.set_reveal_child(false);
            if let Some(p) = self.page_widget.upgrade() {
                p.add_css_class("presenting");
            }
            let p = self.view.current_page();
            self.view.set_single(true);
            self.view.set_fit(Fit::Page);
            self.view.go_to(p, None, None);
            self.exit_rev.set_reveal_child(true);
            let er = self.exit_rev.clone();
            glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || er.set_reveal_child(false));
            self.keep_awake_force(true);
        } else {
            let (single, fit, zoom) = self.before_present.get();
            self.win.widget().unfullscreen();
            if let Some(p) = self.page_widget.upgrade() {
                p.remove_css_class("presenting");
            }
            self.tv.set_reveal_top_bars(true);
            self.chrome.set(true);
            self.exit_rev.set_reveal_child(false);
            let p = self.view.current_page();
            self.view.set_single(single);
            self.view.set_zoom(fit, zoom);
            self.view.go_to(p, None, None);
            self.view.to_left(p);
            self.keep_awake(true);
        }
    }

    // ---------- Saving ----------

    fn save_copy(self: &Rc<Self>) {
        let name = self.name.clone();
        let suggested = if self.dirty.get() {
            let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "pdf"));
            f("{name} (filled in).{ext}", &[("name", &stem), ("ext", &ext)])
        } else {
            name
        };
        let (info, src) = (self.info.clone(), self.path.clone());
        let weak = Rc::downgrade(self);
        crate::ui::actions::save_copy(
            &self.win,
            &suggested,
            Rc::new(move |dest| {
                let (info, src, weak) = (info.clone(), src.clone(), weak.clone());
                Box::pin(async move {
                    let r = match &info {
                        Some(i) => i.save(src, dest).await,
                        None => rt::thread(move || crate::data::save_copy::copy(&src, &dest)).await,
                    };
                    if r.is_ok() {
                        if let Some(me) = weak.upgrade() {
                            me.dirty.set(false);
                        }
                    }
                    r
                })
            }),
        );
    }

    /// A form field changed: every copy of the document gets it, and the pages are drawn again.
    pub fn form_changed(self: &Rc<Self>, change: pdf::FormChange) {
        let Some(info) = self.info.clone() else { return };
        if let Some(d) = self.print_doc.borrow().as_ref() {
            pdf::apply_form(d, &change);
        }
        let weak = Rc::downgrade(self);
        rt::spawn_local(async move {
            info.form(change.clone()).await;
            if let Some(me) = weak.upgrade() {
                me.render.control(Control::Form(change));
                me.dirty.set(true);
                me.refresh_infos();
            }
        });
    }

    /// Back: when a filled-in form isn't saved, asks first.
    fn leave(self: &Rc<Self>) {
        if self.presenting.get() {
            self.present(false);
            return;
        }
        if !self.dirty.get() {
            self.win.nav().pop();
            return;
        }
        let d = adw::AlertDialog::new(Some(t("Save the filled-in form?")), Some(t("Your entries are only in DocCtrl until you save a copy of the document.")));
        d.add_responses(&[("cancel", t("Cancel")), ("discard", t("Discard")), ("save", t("Save a copy…"))]);
        d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
        d.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        d.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("save"));
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, r| {
            let Some(me) = weak.upgrade() else { return };
            match r {
                "discard" => {
                    me.dirty.set(false);
                    me.win.nav().pop();
                }
                "save" => me.save_copy(),
                _ => {}
            }
        });
        d.present(Some(self.win.widget()));
    }

    fn save_soon(self: &Rc<Self>) {
        if let Some(id) = self.save_timer.take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            if let Some(me) = weak.upgrade() {
                me.save_timer.take();
                me.save_state();
            }
        });
        self.save_timer.replace(Some(id));
    }

    /// Where you are, the zoom and the rotation go to the recent documents.
    pub fn save_state(&self) {
        if self.presenting.get() {
            return;
        }
        let st = self.view.state();
        let look = (st.fit, st.zoom, st.rot);
        let (fit, zoom, rot) = (if st.fit == Fit::Page { "page" } else { "width" }, st.zoom, st.rot);
        drop(st);
        let page = self.view.current_page();
        // (Before the kept ones could be read only what was changed by hand counts.)
        let by_hand = self.late.get().is_none_or(|first| first != look);
        recents::update(&self.uri, |r| {
            r.page = page;
            if by_hand {
                r.fit = fit.to_string();
                r.zoom = zoom;
                r.rotation = rot;
            }
        });
    }

    /// The keyring answered after the document was opened: on as if it had been read at the start. ([recents] has put
    /// both together, so what was changed by hand meanwhile is in it.)
    fn kept_came(self: &Rc<Self>, to_page: bool) {
        let Some(r) = recents::get(&self.uri) else { return };
        if !r.fit.is_empty() {
            self.view.set_zoom(if r.fit == "page" { Fit::Page } else { Fit::Width }, r.zoom);
            self.view.set_rotation(r.rotation);
        }
        if let Some(one) = &r.scroll {
            self.set_single(one == "single");
        }
        if let Some(k) = &r.colours {
            self.set_colours_key(k);
        }
        let kept = r.page.min(self.pages().saturating_sub(1));
        if to_page && self.view.current_page() == 0 && kept > 0 {
            // (From its left edge on: the zoom above kept the middle in view.)
            self.view.go_to(kept, None, None);
            self.view.to_left(kept);
        }
        self.save_soon();
    }

    fn keep_awake(&self, on: bool) {
        if on && !crate::data::settings::load().keep_screen_on {
            return self.keep_awake(false);
        }
        self.keep_awake_force(on);
    }

    fn keep_awake_force(&self, on: bool) {
        let Some(app) = crate::app::get() else { return };
        let cookie = self.inhibit.get();
        if on && cookie == 0 {
            let c = app.inhibit(Some(self.win.widget()), gtk::ApplicationInhibitFlags::IDLE, Some(t("Reading a document")));
            self.inhibit.set(c);
        } else if !on && cookie != 0 {
            app.uninhibit(cookie);
            self.inhibit.set(0);
        }
    }

    fn make_thumbnail(self: &Rc<Self>) {
        if !crate::data::settings::load().remember_recents {
            return;
        }
        let path = recents::thumb_path(&self.uri);
        let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().zip(std::fs::metadata(&self.path).and_then(|m| m.modified()).ok()).is_some_and(|(t, d)| t >= d);
        if fresh {
            return;
        }
        let key = JobKey::Preview { page: 0, rot: 0 };
        let weak = Rc::downgrade(self);
        let id = self.render.listen(move |k| {
            if k != key {
                return;
            }
            let Some(me) = weak.upgrade() else { return };
            if let Some(tex) = me.render.get(&key) {
                recents::save_thumb(&me.uri, &tex.save_to_png_bytes());
                crate::events::emit(crate::events::Event::Recents);
            }
        });
        self.thumb_listener.set(id);
        self.render.want(crate::ui::render::OTHER, vec![key]);
    }
}

fn fillable(k: &FieldKind) -> bool {
    matches!(k, FieldKind::Text { .. } | FieldKind::Check(_) | FieldKind::Radio(_) | FieldKind::Choice { .. })
}

/// The character nearest to a point, within [max] points.
fn nearest_char(text: &PageText, x: f64, y: f64, max: f64) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (i, r) in text.rects.iter().enumerate() {
        if text.chars[i] == '\n' || (r.x2 - r.x1).abs() < 0.01 {
            continue;
        }
        let d = r.distance(x, y);
        if d == 0.0 {
            return Some(i);
        }
        if d <= max && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The word around character [i].
fn word_at(chars: &[char], i: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '’' || c == '-' || c == '_';
    if !is_word(chars[i]) {
        return (i, i);
    }
    let mut a = i;
    while a > 0 && is_word(chars[a - 1]) {
        a -= 1;
    }
    let mut b = i;
    while b + 1 < chars.len() && is_word(chars[b + 1]) {
        b += 1;
    }
    (a, b)
}

/// The selected characters as one rectangle per line.
fn line_rects(text: &PageText, lo: usize, hi: usize) -> Vec<Rect> {
    let mut out: Vec<Rect> = vec![];
    for i in lo..=hi.min(text.rects.len().saturating_sub(1)) {
        if text.chars[i] == '\n' {
            continue;
        }
        let r = text.rects[i];
        if (r.x2 - r.x1).abs() < 0.01 && (r.y2 - r.y1).abs() < 0.01 {
            continue;
        }
        if let Some(last) = out.last_mut() {
            let same_line = (last.y1 - r.y1).abs() < (r.y2 - r.y1).abs() * 0.5 && r.x1 >= last.x1 - 1.0;
            if same_line {
                last.x2 = last.x2.max(r.x2);
                last.y1 = last.y1.min(r.y1);
                last.y2 = last.y2.max(r.y2);
                continue;
            }
        }
        out.push(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> PageText {
        let chars: Vec<char> = s.chars().collect();
        let rects = chars.iter().enumerate().map(|(i, _)| Rect { x1: i as f64 * 10.0, y1: 0.0, x2: i as f64 * 10.0 + 9.0, y2: 12.0 }).collect();
        PageText { chars, rects }
    }

    #[test]
    fn words_and_lines() {
        let tx = text("hello big world");
        assert_eq!(nearest_char(&tx, 65.0, 5.0, 5.0), Some(6));
        assert_eq!(word_at(&tx.chars, 7), (6, 8));
        assert_eq!(word_at(&tx.chars, 5), (5, 5));
        let r = line_rects(&tx, 0, 14);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].x1, r[0].x2), (0.0, 149.0));
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        debug!("reader for {} closed", self.name);
        self.keep_awake_force(false);
        self.render.unlisten(self.thumb_listener.get());
        if let Some(i) = &self.info {
            i.stop_search();
        }
    }
}

impl Reader {
    pub fn print_doc_missing(&self) -> bool {
        self.print_doc.borrow().is_none()
    }

    /// Draws page [n] for printing (the main thread's own copy of the document, which gets every
    /// filled-in form field too).
    pub fn print_page(&self, n: usize, cr: &gtk::cairo::Context) {
        if let Some(d) = self.print_doc.borrow().as_ref() {
            d.print_page(n, cr);
        }
    }
}

/// What a new bookmark says. Before the keyring has answered it is only in memory.
pub fn bookmark_added() -> &'static str {
    if recents::locked() { t("Bookmark added. It's saved as soon as this phone's keyring answers. Leave DocCtrl open until then.") } else { t("Bookmark added") }
}
