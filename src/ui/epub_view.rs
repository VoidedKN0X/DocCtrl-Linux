// SPDX-License-Identifier: GPL-3.0-only
//! The e-book reader: the whole book as reflowing text (headings, paragraphs, lists, quotes, code
//! and pictures), in the font and size you choose, with the book's contents, bookmarks, search,
//! text selection and the same page colours as for PDFs. Where you were is remembered.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::data::{recents, settings};
use crate::doc::epub::{Block, Book, Span};
use crate::i18n::{f, t};
use crate::picsize;
use crate::rt;
use crate::ui::reader::TempFile;
use crate::ui::widgets::*;
use crate::ui::window::Window;

thread_local! {
    static OPEN: RefCell<Vec<Weak<EpubView>>> = const { RefCell::new(vec![]) };
    static FONT: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

pub fn save_all() {
    let list: Vec<Rc<EpubView>> = OPEN.with(|o| o.borrow().iter().filter_map(|w| w.upgrade()).collect());
    for v in list {
        v.save_state();
    }
}

/// The book's font and size, for every open book.
fn apply_font() {
    let s = settings::load();
    let Some(display) = gdk::Display::default() else { return };
    let css = format!(
        "textview.book {{ font-family: {}; font-size: {}pt; }}",
        if s.serif { "serif" } else { "sans-serif" },
        // 17 px at 100 %, in pt so the phone's text size setting counts too.
        (17.0 * 0.75 * s.text_size as f64 / 100.0 * 4.0).round() / 4.0
    );
    FONT.with(|p| {
        let mut p = p.borrow_mut();
        let provider = p.get_or_insert_with(|| {
            let pr = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(&display, &pr, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
            pr
        });
        provider.load_from_string(&css);
    });
}

pub struct EpubView {
    win: Window,
    uri: String,
    name: String,
    path: PathBuf,
    _temp: Option<Rc<TempFile>>,
    book: Book,
    text: gtk::TextView,
    sc: gtk::ScrolledWindow,
    subtitle: gtk::Label,
    links: RefCell<HashMap<String, String>>,
    search_rev: gtk::Revealer,
    search_entry: gtk::SearchEntry,
    search_count: gtk::Label,
    hits: RefCell<Vec<(i32, i32)>>,
    hit: Cell<usize>,
    colours: RefCell<String>,
    save_timer: RefCell<Option<glib::SourceId>>,
    actions: gio::SimpleActionGroup,
    inhibit: Cell<u32>,
}

pub fn open(win: &Window, path: PathBuf, uri: String, name: String, temp: Option<Rc<TempFile>>) {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(&name, None).hb);
    tv.set_content(Some(&spinner()));
    let np = adw::NavigationPage::builder().title(&name).child(&tv).build();
    win.push(&np);
    let w = win.clone();
    rt::spawn_local(async move {
        let p2 = path.clone();
        match rt::thread(move || crate::doc::epub::open(&p2)).await {
            Ok(book) => EpubView::build(&w, &np, path, uri, name, temp, book),
            Err(e) => {
                let body = if e == crate::doc::epub::INCOMPLETE { t("This book is incomplete: the file ends too early or part of it is damaged, for example after a download that stopped. Get the book again.") } else { t("The file is damaged or isn't a kind DocCtrl can read.") };
                tv.set_content(Some(&message_view("dialog-warning-symbolic", &f("Couldn't open {name}", &[("name", &name)]), Some(body), None)))
            }
        }
    });
}

impl EpubView {
    fn build(win: &Window, np: &adw::NavigationPage, path: PathBuf, uri: String, name: String, temp: Option<Rc<TempFile>>, book: Book) {
        apply_font();
        let s = settings::load();
        let rec = recents::get(&uri);
        let title = if book.title.is_empty() { name.clone() } else { book.title.clone() };
        let text = gtk::TextView::builder().editable(false).cursor_visible(false).wrap_mode(gtk::WrapMode::WordChar).pixels_below_lines(2).top_margin(20).bottom_margin(120).left_margin(22).right_margin(22).css_classes(["book"]).build();
        let sc = gtk::ScrolledWindow::builder().child(&text).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        let tv = adw::ToolbarView::new();
        let bar = BackBar::new("", None);
        let titles = vbox(0);
        titles.set_valign(gtk::Align::Center);
        titles.set_hexpand(true);
        titles.append(&gtk::Label::builder().label(&title).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["reader-title"]).build());
        let subtitle = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label"]).build();
        titles.append(&subtitle);
        bar.hb.pack_start(&titles);
        tv.add_top_bar(&bar.hb);
        let search_entry = gtk::SearchEntry::builder().hexpand(true).placeholder_text(t("Find in book")).build();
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
        let search_rev = gtk::Revealer::builder().child(&sbox).transition_type(gtk::RevealerTransitionType::SlideDown).build();
        tv.add_top_bar(&search_rev);
        tv.set_content(Some(&sc));
        np.set_child(Some(&tv));
        let colours = rec.as_ref().and_then(|r| r.colours.clone()).unwrap_or_else(|| s.colours.clone());
        let me = Rc::new(EpubView {
            win: win.clone(),
            uri: uri.clone(),
            name: name.clone(),
            path,
            _temp: temp,
            book,
            text: text.clone(),
            sc: sc.clone(),
            subtitle,
            links: RefCell::new(HashMap::new()),
            search_rev,
            search_entry,
            search_count,
            hits: RefCell::new(vec![]),
            hit: Cell::new(0),
            colours: RefCell::new(colours),
            save_timer: RefCell::new(None),
            actions: gio::SimpleActionGroup::new(),
            inhibit: Cell::new(0),
        });
        OPEN.with(|o| o.borrow_mut().push(Rc::downgrade(&me)));
        me.fill();
        me.apply_colours();
        // Text size and font follow Settings.
        crate::events::on(crate::events::Event::Settings, &text, apply_font);
        {
            let weak = Rc::downgrade(&me);
            crate::theme::on_change(move || {
                if let Some(me) = weak.upgrade() {
                    me.apply_colours();
                }
            });
        }
        let weak = Rc::downgrade(&me);
        bar.pack_end(&square_button("system-search-symbolic", t("Find in book"), move || {
            if let Some(me) = weak.upgrade() {
                me.toggle_search(true);
            }
        }));
        let menu_btn = gtk::MenuButton::builder().icon_name("view-more-symbolic").css_classes(["square-button"]).tooltip_text(t("More")).valign(gtk::Align::Center).build();
        bar.pack_end(&menu_btn);
        me.setup_menu(&menu_btn);
        me.wire_search();
        me.wire_links();
        // Text no wider than a comfortable line on big screens (the width shows in the
        // horizontal adjustment's page size).
        {
            let tv2 = text.clone();
            sc.hadjustment().connect_changed(move |a| {
                let m = ((a.page_size() as i32 - 680) / 2).max(22);
                if tv2.left_margin() != m {
                    tv2.set_left_margin(m);
                    tv2.set_right_margin(m);
                }
            });
        }
        {
            let weak = Rc::downgrade(&me);
            sc.vadjustment().connect_value_changed(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.update_subtitle();
                    me.save_soon();
                }
            });
        }
        {
            let weak = Rc::downgrade(&me);
            np.connect_hidden(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.save_state();
                }
            });
            let keep = me.clone();
            np.connect_unrealize(move |_| {
                keep.keep_awake(false);
            });
            let weak = Rc::downgrade(&me);
            np.connect_shown(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.keep_awake(true);
                }
            });
        }
        me.keep_awake(true);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&me);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(me) = weak.upgrade() else { return glib::Propagation::Proceed };
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            match key {
                gdk::Key::f if ctrl => me.toggle_search(true),
                gdk::Key::Escape if me.search_rev.reveals_child() => me.toggle_search(false),
                gdk::Key::plus | gdk::Key::equal if ctrl => me.step_size(1),
                gdk::Key::minus if ctrl => me.step_size(-1),
                // (The search field itself never has the focus: the text inside it does.)
                gdk::Key::Page_Down | gdk::Key::space if me.search_entry.focus_child().is_none() => {
                    let a = me.sc.vadjustment();
                    a.set_value(a.value() + a.page_size() * 0.9);
                }
                gdk::Key::Page_Up => {
                    let a = me.sc.vadjustment();
                    a.set_value(a.value() - a.page_size() * 0.9);
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        np.add_controller(keys);
        recents::update(&uri, |r| {
            r.name = title.clone();
            r.kind = "epub".into();
            r.pages = me.book.chapters.len();
            r.opened = crate::data::paths::now_ms();
        });
        crate::events::emit(crate::events::Event::Recents);
        me.make_thumbnail();
        // The keyring hasn't answered yet: the place in this book and its colours come later.
        if rec.is_none() && recents::locked() {
            let (weak, late) = (Rc::downgrade(&me), Cell::new(true));
            crate::events::on(crate::events::Event::Recents, &me.text, move || {
                let Some(me) = weak.upgrade().filter(|_| late.get() && !recents::locked()) else { return };
                late.set(false);
                let Some(r) = recents::get(&me.uri) else { return };
                if let Some(k) = &r.colours {
                    me.set_colours(k);
                }
                if me.top_offset() == 0 && r.position > 0.0 {
                    me.scroll_to_offset(r.position as i32);
                }
            });
        }
        // Back where you were.
        let offset = rec.map(|r| r.position as i32).unwrap_or(0);
        let weak = Rc::downgrade(&me);
        glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            if let Some(me) = weak.upgrade() {
                if offset > 0 {
                    me.scroll_to_offset(offset);
                    // (The text is still being laid out: the percentage above it is right a moment later.)
                    let weak = weak.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(700), move || {
                        if let Some(me) = weak.upgrade() {
                            me.update_subtitle();
                        }
                    });
                }
                me.update_subtitle();
            }
        });
        if let Ok(v) = hook!("DOCCTRL_READER") {
            unsafe { std::env::remove_var("DOCCTRL_READER") };
            let weak = Rc::downgrade(&me);
            glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
                let Some(me) = weak.upgrade() else { return };
                for step in v.split(',') {
                    let (k, arg) = step.split_once(':').unwrap_or((step, ""));
                    match k {
                        "outline" => me.contents(),
                        "search" => {
                            me.toggle_search(true);
                            me.search_entry.set_text(arg);
                            me.run_search();
                        }
                        "night" | "sepia" | "normal" => me.set_colours(k),
                        "size" => {
                            if let Ok(n) = arg.parse::<u32>() {
                                settings::update(|s| s.text_size = n);
                                apply_font();
                            }
                        }
                        "chapter" => {
                            if let Ok(n) = arg.parse::<usize>() {
                                me.go_chapter(n, 0);
                            }
                        }
                        "props" => me.props(),
                        _ => {}
                    }
                }
            });
        }
    }

    fn tags(&self) {
        let b = self.text.buffer();
        let tt = b.tag_table();
        let add = |name: &str, f: &dyn Fn(&gtk::TextTag)| {
            if tt.lookup(name).is_none() {
                let tag = gtk::TextTag::new(Some(name));
                f(&tag);
                tt.add(&tag);
            }
        };
        for (n, scale) in [(1, 1.6), (2, 1.4), (3, 1.25), (4, 1.12), (5, 1.05), (6, 1.0)] {
            add(&format!("h{n}"), &|t| {
                t.set_scale(scale);
                t.set_weight(700);
                t.set_pixels_above_lines(18);
                t.set_pixels_below_lines(10);
                t.set_family(Some("sans-serif"));
            });
        }
        add("p", &|t| t.set_pixels_below_lines(12));
        add("quote", &|t| {
            t.set_left_margin(24);
            t.set_style(gtk::pango::Style::Italic);
            t.set_pixels_below_lines(12);
        });
        add("pre", &|t| {
            t.set_family(Some("monospace"));
            t.set_scale(0.85);
            t.set_pixels_below_lines(12);
            t.set_wrap_mode(gtk::WrapMode::Char);
        });
        for d in 1..=4 {
            add(&format!("li{d}"), &|t| {
                t.set_left_margin(18 * d);
                t.set_indent(-14);
                t.set_pixels_below_lines(6);
            });
        }
        add("b", &|t| t.set_weight(700));
        add("i", &|t| t.set_style(gtk::pango::Style::Italic));
        add("tt", &|t| t.set_family(Some("monospace")));
        add("sup", &|t| {
            t.set_rise(6 * gtk::pango::SCALE);
            t.set_scale(0.7);
        });
        add("link", &|t| t.set_underline(gtk::pango::Underline::Single));
        add("center", &|t| {
            t.set_justification(gtk::Justification::Center);
            t.set_pixels_below_lines(12);
        });
        add("rule", &|t| {
            t.set_justification(gtk::Justification::Center);
            t.set_pixels_above_lines(8);
            t.set_pixels_below_lines(16);
        });
        add("chapter", &|t| t.set_pixels_above_lines(36));
        add("hit", &|t| t.set_background_rgba(Some(&gdk::RGBA::new(1.0, 0.8, 0.1, 0.4))));
        add("hit-now", &|t| t.set_background_rgba(Some(&gdk::RGBA::new(1.0, 0.5, 0.0, 0.7))));
    }

    fn insert_spans(&self, iter: &mut gtk::TextIter, spans: &[Span], block_tag: &str) {
        let b = self.text.buffer();
        for s in spans {
            let mut names = vec![block_tag.to_string()];
            if s.bold {
                names.push("b".into());
            }
            if s.italic {
                names.push("i".into());
            }
            if s.mono {
                names.push("tt".into());
            }
            if s.sup {
                names.push("sup".into());
            }
            if let Some(l) = &s.link {
                names.push("link".into());
                let n = format!("href{}", self.links.borrow().len());
                let tag = gtk::TextTag::new(Some(&n));
                b.tag_table().add(&tag);
                self.links.borrow_mut().insert(n.clone(), l.clone());
                names.push(n);
            }
            let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            b.insert_with_tags_by_name(iter, &s.text, &refs);
        }
    }

    /// The whole book into the text view, with a mark at every chapter and anchor.
    fn fill(self: &Rc<Self>) {
        self.tags();
        let b = self.text.buffer();
        let mut it = b.end_iter();
        for (ci, ch) in self.book.chapters.iter().enumerate() {
            let anchored: std::collections::HashSet<usize> = ch.anchors.values().copied().collect();
            b.create_mark(Some(&format!("ch{ci}")), &it, true);
            for (bi, block) in ch.blocks.iter().enumerate() {
                if anchored.contains(&bi) {
                    b.create_mark(Some(&format!("ch{ci}-b{bi}")), &it, true);
                }
                let first = bi == 0 && ci > 0;
                match block {
                    Block::Heading(n, spans) => {
                        let tag = format!("h{}", (*n).clamp(1, 6));
                        let start = it.offset();
                        self.insert_spans(&mut it, spans, &tag);
                        if first {
                            b.apply_tag_by_name("chapter", &b.iter_at_offset(start), &it);
                        }
                    }
                    Block::Para(spans) => self.insert_spans(&mut it, spans, "p"),
                    Block::Quote(spans) => self.insert_spans(&mut it, spans, "quote"),
                    Block::Item(d, spans) => {
                        let tag = format!("li{}", (*d).clamp(1, 4));
                        b.insert_with_tags_by_name(&mut it, "•  ", &[&tag]);
                        self.insert_spans(&mut it, spans, &tag);
                    }
                    Block::Pre(t) => b.insert_with_tags_by_name(&mut it, t, &["pre"]),
                    Block::Rule => b.insert_with_tags_by_name(&mut it, "⁂", &["rule"]),
                    Block::Picture(src, alt) => {
                        let Some(bytes) = self.book.pictures.get(src).cloned() else {
                            if !alt.is_empty() {
                                b.insert_with_tags_by_name(&mut it, &format!("[{alt}]"), &["center"]);
                                b.insert(&mut it, "\n");
                            }
                            continue;
                        };
                        if let Some(why) = crate::doc::images::refused(&bytes) {
                            b.insert_with_tags_by_name(&mut it, &format!("[{}]", t(why)), &["center"]);
                            b.insert(&mut it, "\n");
                            continue;
                        }
                        let (w, h) = crate::doc::images::size_of(&bytes).map(|(w, h)| (w as i32, h as i32)).unwrap_or((300, 200));
                        let anchor = b.create_child_anchor(&mut it);
                        let start = b.iter_at_offset(it.offset() - 1);
                        b.apply_tag_by_name("center", &start, &it);
                        let pic = gtk::Picture::builder().can_shrink(true).content_fit(gtk::ContentFit::Contain).build();
                        // At most the phone's width (360) less the text's side margins (2 × 22), or the
                        // picture would widen the whole page past the screen.
                        let max_w = 312.min(w.max(16));
                        pic.set_size_request(max_w, (max_w as f64 * h as f64 / w.max(1) as f64) as i32);
                        if !alt.is_empty() {
                            pic.set_alternative_text(Some(alt));
                        }
                        self.text.add_child_at_anchor(&pic, &anchor);
                        let p2 = pic.downgrade();
                        rt::spawn_local(async move {
                            let tex = rt::thread(move || {
                                let _turn = picsize::turn_for(&bytes);
                                gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
                            })
                            .await;
                            if let (Some(p), Some(tex)) = (p2.upgrade(), tex) {
                                p.set_paintable(Some(&tex));
                            }
                        });
                    }
                }
                b.insert(&mut it, "\n");
            }
        }
    }

    fn scroll_to_offset(&self, offset: i32) {
        let b = self.text.buffer();
        let it = b.iter_at_offset(offset);
        let m = b.create_mark(None, &it, true);
        self.text.scroll_to_mark(&m, 0.0, true, 0.0, 0.0);
        b.delete_mark(&m);
    }

    fn go_chapter(&self, ch: usize, block: usize) {
        let b = self.text.buffer();
        let m = b.mark(&format!("ch{ch}-b{block}")).or_else(|| b.mark(&format!("ch{ch}")));
        if let Some(m) = m {
            self.text.scroll_to_mark(&m, 0.0, true, 0.0, 0.0);
        }
    }

    /// The character at the top of the screen.
    fn top_offset(&self) -> i32 {
        let x = self.text.left_margin() + 2;
        let y = self.text.window_to_buffer_coords(gtk::TextWindowType::Widget, 0, 0).1 + 4;
        // (Between two paragraphs, or beside a picture, there is no character: the next one below, never the start of the book.)
        (0..20).find_map(|n| self.text.iter_at_location(x, y + 6 * n)).map_or_else(|| self.text.line_at_y(y).0.offset(), |i| i.offset())
    }

    fn chapter_at(&self, offset: i32) -> usize {
        let b = self.text.buffer();
        let mut found = 0;
        for i in 0..self.book.chapters.len() {
            if let Some(m) = b.mark(&format!("ch{i}")) {
                if b.iter_at_mark(&m).offset() <= offset {
                    found = i;
                } else {
                    break;
                }
            }
        }
        found
    }

    fn update_subtitle(&self) {
        let off = self.top_offset();
        let total = self.text.buffer().char_count().max(1);
        let ch = self.chapter_at(off);
        let title = self.book.chapter_title(ch);
        let pct = (off as f64 * 100.0 / total as f64).round() as i32;
        self.subtitle.set_label(&if title.is_empty() { format!("{pct}%") } else { format!("{title} · {pct}%") });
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

    pub fn save_state(&self) {
        let off = self.top_offset();
        debug!("epub place {off} at {} of {} mapped {}", self.sc.vadjustment().value(), self.sc.vadjustment().upper(), self.text.is_mapped());
        let ch = self.chapter_at(off);
        recents::update(&self.uri, |r| {
            r.position = off as f64;
            r.page = ch;
        });
    }

    fn keep_awake(&self, on: bool) {
        let Some(app) = crate::app::get() else { return };
        let on = on && settings::load().keep_screen_on;
        let cookie = self.inhibit.get();
        if on && cookie == 0 {
            self.inhibit.set(app.inhibit(Some(self.win.widget()), gtk::ApplicationInhibitFlags::IDLE, Some(t("Reading a book"))));
        } else if !on && cookie != 0 {
            app.uninhibit(cookie);
            self.inhibit.set(0);
        }
    }

    fn apply_colours(&self) {
        let k = self.colours.borrow().clone();
        for c in ["book-night", "book-sepia", "book-paper"] {
            self.text.remove_css_class(c);
        }
        let dark = adw::StyleManager::default().is_dark();
        match k.as_str() {
            "night" => self.text.add_css_class("book-night"),
            "sepia" => self.text.add_css_class("book-sepia"),
            "auto" if dark => self.text.add_css_class("book-night"),
            _ => {}
        }
        let link = if k == "sepia" { gdk::RGBA::new(0.45, 0.25, 0.1, 1.0) } else {
            let p = crate::theme::palette();
            gdk::RGBA::new(p.accent.0, p.accent.1, p.accent.2, 1.0)
        };
        if let Some(tag) = self.text.buffer().tag_table().lookup("link") {
            tag.set_foreground_rgba(Some(&link));
        }
    }

    fn set_colours(&self, k: &str) {
        self.colours.replace(k.to_string());
        self.apply_colours();
        if let Some(a) = self.actions.lookup_action("colours").and_downcast::<gio::SimpleAction>() {
            a.set_state(&k.to_variant());
        }
        recents::update(&self.uri, |r| r.colours = Some(k.to_string()));
    }

    fn step_size(&self, d: i32) {
        let cur = settings::load().text_size;
        let sizes = settings::TEXT_SIZES;
        let i = sizes.iter().position(|x| *x == cur).unwrap_or(2) as i32;
        let n = sizes[(i + d).clamp(0, sizes.len() as i32 - 1) as usize];
        let off = self.top_offset();
        settings::update(|s| s.text_size = n);
        apply_font();
        let me_text = self.text.clone();
        glib::idle_add_local_once(move || {
            let b = me_text.buffer();
            let m = b.create_mark(None, &b.iter_at_offset(off), true);
            me_text.scroll_to_mark(&m, 0.0, true, 0.0, 0.0);
            b.delete_mark(&m);
        });
    }

    // ---------- Links ----------

    fn wire_links(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |g, n, x, y| {
            let Some(me) = weak.upgrade() else { return };
            if n != 1 || me.text.buffer().has_selection() {
                return;
            }
            let (bx, by) = me.text.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let Some(it) = me.text.iter_at_location(bx, by) else { return };
            let target = it.tags().iter().filter_map(|t| t.name()).find_map(|n| me.links.borrow().get(n.as_str()).cloned());
            if let Some(target) = target {
                g.set_state(gtk::EventSequenceState::Claimed);
                me.follow(&target);
            }
        });
        self.text.add_controller(click);
    }

    fn follow(self: &Rc<Self>, target: &str) {
        if target.contains("://") || target.starts_with("mailto:") {
            let u = target.to_string();
            let w = self.win.clone();
            confirm(self.win.widget(), t("Open this link?"), &f("The book links to:\n{uri}\n\nIt opens in your browser, outside DocCtrl.", &[("uri", &u)]), t("Open"), false, move || {
                if !crate::sandbox::open_uri(&u) {
                    w.toast(t("Couldn't open the link"));
                }
            });
            return;
        }
        if let Some((ch, block)) = self.book.locate(target) {
            self.go_chapter(ch, block);
        }
    }

    // ---------- Search ----------

    fn toggle_search(self: &Rc<Self>, on: bool) {
        self.search_rev.set_reveal_child(on);
        if on {
            self.search_entry.grab_focus();
        } else {
            self.search_entry.set_text("");
            self.clear_hits();
            self.search_count.set_label("");
        }
    }

    fn clear_hits(&self) {
        let b = self.text.buffer();
        b.remove_tag_by_name("hit", &b.start_iter(), &b.end_iter());
        b.remove_tag_by_name("hit-now", &b.start_iter(), &b.end_iter());
        self.hits.borrow_mut().clear();
    }

    fn wire_search(self: &Rc<Self>) {
        let strip = self.search_count.parent().and_downcast::<gtk::Box>().expect("strip");
        for (icon, tip, fwd) in [("go-up-symbolic", t("Previous match"), false), ("go-down-symbolic", t("Next match"), true)] {
            let weak = Rc::downgrade(self);
            let b = square_button(icon, tip, move || {
                if let Some(me) = weak.upgrade() {
                    me.next_hit(fwd);
                }
            });
            b.add_css_class("small");
            strip.append(&b);
        }
        let weak = Rc::downgrade(self);
        let close = square_button("window-close-symbolic", t("Close search"), move || {
            if let Some(me) = weak.upgrade() {
                me.toggle_search(false);
            }
        });
        close.add_css_class("small");
        strip.append(&close);
        let weak = Rc::downgrade(self);
        self.search_entry.connect_activate(move |_| {
            if let Some(me) = weak.upgrade() {
                if me.hits.borrow().is_empty() { me.run_search() } else { me.next_hit(true) }
            }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |_| {
            if let Some(me) = weak.upgrade() {
                me.run_search();
            }
        });
    }

    fn run_search(&self) {
        self.clear_hits();
        let q = self.search_entry.text().trim().to_string();
        if q.chars().count() < 2 {
            self.search_count.set_label("");
            return;
        }
        let b = self.text.buffer();
        let mut it = b.start_iter();
        let mut hits = vec![];
        while let Some((a, z)) = it.forward_search(&q, gtk::TextSearchFlags::CASE_INSENSITIVE | gtk::TextSearchFlags::TEXT_ONLY, None) {
            b.apply_tag_by_name("hit", &a, &z);
            hits.push((a.offset(), z.offset()));
            it = z;
            if hits.len() >= 5000 {
                break;
            }
        }
        // The first match after where you are.
        let here = self.top_offset();
        let first = hits.iter().position(|(a, _)| *a >= here).unwrap_or(0);
        *self.hits.borrow_mut() = hits;
        self.hit.set(first);
        if self.hits.borrow().is_empty() {
            self.search_count.set_label(t("No matches"));
        } else {
            self.show_hit();
        }
    }

    fn next_hit(&self, fwd: bool) {
        let n = self.hits.borrow().len();
        if n == 0 {
            return;
        }
        let i = self.hit.get();
        self.hit.set(if fwd { (i + 1) % n } else { (i + n - 1) % n });
        self.show_hit();
    }

    fn show_hit(&self) {
        let b = self.text.buffer();
        b.remove_tag_by_name("hit-now", &b.start_iter(), &b.end_iter());
        let (cur, total) = {
            let hits = self.hits.borrow();
            (hits.get(self.hit.get()).copied(), hits.len())
        };
        let Some((a, z)) = cur else { return };
        let (ia, iz) = (b.iter_at_offset(a), b.iter_at_offset(z));
        b.apply_tag_by_name("hit-now", &ia, &iz);
        let m = b.create_mark(None, &ia, true);
        self.text.scroll_to_mark(&m, 0.1, true, 0.0, 0.3);
        b.delete_mark(&m);
        self.search_count.set_label(&f("{n} of {total}", &[("n", &(self.hit.get() + 1)), ("total", &total)]));
    }

    // ---------- Menu ----------

    fn setup_menu(self: &Rc<Self>, button: &gtk::MenuButton) {
        let a = &self.actions;
        let add = |name: &str, f: Box<dyn Fn(&Rc<EpubView>)>| {
            let act = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            act.connect_activate(move |_, _| {
                if let Some(me) = weak.upgrade() {
                    f(&me);
                }
            });
            a.add_action(&act);
        };
        add("contents", Box::new(|me| me.contents()));
        add("bookmark", Box::new(|me| me.add_bookmark()));
        add("bigger", Box::new(|me| me.step_size(1)));
        add("smaller", Box::new(|me| me.step_size(-1)));
        add("props", Box::new(|me| me.props()));
        add("openwith", Box::new(|me| crate::ui::actions::open_with(&me.win, &me.path)));
        add("save", Box::new(|me| {
            let src = me.path.clone();
            crate::ui::actions::save_copy(&me.win, &me.name, Rc::new(move |dest| {
                let src = src.clone();
                Box::pin(async move { rt::thread(move || crate::data::save_copy::copy(&src, &dest)).await })
            }));
        }));
        let serif = gio::SimpleAction::new_stateful("serif", None, &settings::load().serif.to_variant());
        serif.connect_activate(|act, _| {
            let on = !act.state().and_then(|s| s.get::<bool>()).unwrap_or(true);
            act.set_state(&on.to_variant());
            settings::update(|s| s.serif = on);
            apply_font();
        });
        a.add_action(&serif);
        let colours = gio::SimpleAction::new_stateful("colours", Some(glib::VariantTy::STRING), &self.colours.borrow().to_variant());
        let weak = Rc::downgrade(self);
        colours.connect_activate(move |_, v| {
            if let (Some(me), Some(v)) = (weak.upgrade(), v.and_then(|v| v.str().map(|s| s.to_string()))) {
                me.set_colours(&v);
            }
        });
        a.add_action(&colours);
        let menu = gio::Menu::new();
        let nav = gio::Menu::new();
        nav.append(Some(t("Contents and bookmarks")), Some("book.contents"));
        nav.append(Some(t("Bookmark this place")), Some("book.bookmark"));
        menu.append_section(None, &nav);
        let text = gio::Menu::new();
        text.append(Some(t("Bigger text")), Some("book.bigger"));
        text.append(Some(t("Smaller text")), Some("book.smaller"));
        text.append(Some(t("Serif font")), Some("book.serif"));
        menu.append_section(None, &text);
        let col = gio::Menu::new();
        col.append(Some(t("Normal colours")), Some("book.colours::normal"));
        col.append(Some(t("Night")), Some("book.colours::night"));
        col.append(Some(t("Sepia")), Some("book.colours::sepia"));
        col.append(Some(t("Night when the app is dark")), Some("book.colours::auto"));
        menu.append_submenu(Some(t("Page colours")), &col);
        let more = gio::Menu::new();
        more.append(Some(t("Open with…")), Some("book.openwith"));
        more.append(Some(t("Save a copy…")), Some("book.save"));
        more.append(Some(t("Book details")), Some("book.props"));
        menu.append_section(None, &more);
        // On the button itself: from the page around it the menu doesn't find them, and every line is grey.
        button.insert_action_group("book", Some(&self.actions));
        button.set_menu_model(Some(&menu));
    }

    fn add_bookmark(self: &Rc<Self>) {
        let off = self.top_offset();
        let ch = self.chapter_at(off);
        let title = self.book.chapter_title(ch);
        let default = if title.is_empty() { f("Chapter {n}", &[("n", &(ch + 1))]) } else { title };
        let (uri, w) = (self.uri.clone(), self.win.clone());
        crate::ui::actions::text_dialog(&self.win, t("Add bookmark"), None, &default, t("Name"), t("Add"), |s| !s.trim().is_empty(), move |name| {
            recents::update(&uri, |r| {
                r.bookmarks.retain(|b| b.page != off as usize);
                r.bookmarks.push(recents::Bookmark { page: off as usize, title: name.trim().to_string(), created: crate::data::paths::now_ms() });
            });
            w.toast(crate::ui::reader::bookmark_added());
        });
    }

    fn contents(self: &Rc<Self>) {
        let stack = adw::ViewStack::new();
        let d = adw::Dialog::builder().content_width(520).content_height(640).title(t("Contents")).build();
        let tv = adw::ToolbarView::new();
        let hb = adw::HeaderBar::new();
        hb.set_title_widget(Some(&adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build()));
        tv.add_top_bar(&hb);
        tv.set_content(Some(&stack));
        d.set_child(Some(&tv));
        // Contents: the book's own table, else its chapters.
        let items: Vec<(String, usize, usize, Option<String>)> = if self.book.toc.is_empty() {
            (0..self.book.chapters.len()).map(|i| (self.book.chapter_title(i), 0, i, None)).filter(|(t, ..)| !t.is_empty()).collect()
        } else {
            self.book.toc.iter().map(|x| (x.title.clone(), x.depth, x.chapter, x.anchor.clone())).collect()
        };
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["navigation-sidebar"]).build();
        let mut opens = Vec::new();
        for (title, depth, ch, anchor) in items {
            let l = gtk::Label::builder().label(if title.is_empty() { "—" } else { &title }).xalign(0.0).wrap(true).margin_start(16 + 18 * depth.min(5) as i32).margin_end(16).margin_top(10).margin_bottom(10).build();
            if depth == 0 {
                l.add_css_class("outline-top");
            }
            let row = gtk::ListBoxRow::builder().child(&l).activatable(true).build();
            let (weak, d2) = (Rc::downgrade(self), d.clone());
            let gesture = move || {
                d2.close();
                if let Some(me) = weak.upgrade() {
                    let block = anchor.as_ref().and_then(|a| me.book.chapters.get(ch).and_then(|c| c.anchors.get(a).copied())).unwrap_or(0);
                    me.go_chapter(ch, block);
                }
            };
            opens.push(Box::new(gesture) as Box<dyn Fn()>);
            list.append(&row);
        }
        // (A tap only comes as the list's signal, and the row's own one leads back to it.)
        list.connect_row_activated(move |_, r| {
            if let Some(open) = opens.get(r.index().max(0) as usize) {
                open();
            }
        });
        stack.add_titled_with_icon(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build(), Some("contents"), t("Contents"), "view-list-symbolic");
        let marks = recents::get(&self.uri).map(|r| r.bookmarks).unwrap_or_default();
        let bm: gtk::Widget = if marks.is_empty() {
            message_view("user-bookmarks-symbolic", t("No bookmarks"), Some(t("Use Bookmark this place in the menu to come back to it here.")), None).upcast()
        } else {
            let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_top(8).margin_bottom(16).valign(gtk::Align::Start).build();
            let total = self.text.buffer().char_count().max(1);
            for b in marks {
                let (weak, d2, off) = (Rc::downgrade(self), d.clone(), b.page as i32);
                let row = action_row(&b.title, Some(&format!("{}%", (off as f64 * 100.0 / total as f64).round())), Some("user-bookmarks-symbolic"), move || {
                    d2.close();
                    if let Some(me) = weak.upgrade() {
                        me.scroll_to_offset(off);
                    }
                });
                let rm = gtk::Button::builder().icon_name("user-trash-symbolic").css_classes(["flat"]).tooltip_text(t("Remove bookmark")).valign(gtk::Align::Center).build();
                let (uri, l2, r2) = (self.uri.clone(), l.clone(), row.clone());
                rm.connect_clicked(move |_| {
                    recents::update(&uri, |r| r.bookmarks.retain(|x| x.page != off as usize));
                    l2.remove(&r2);
                });
                row.add_suffix(&rm);
                l.append(&row);
            }
            gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&l).build().upcast()
        };
        stack.add_titled_with_icon(&bm, Some("bookmarks"), t("Bookmarks"), "user-bookmarks-symbolic");
        d.present(Some(self.win.widget()));
    }

    fn props(&self) {
        let (_d, list) = crate::ui::actions::sheet(&self.win, Some(t("Book details")));
        let add = |title: &str, value: &str| {
            if value.trim().is_empty() {
                return;
            }
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(title)).subtitle(glib::markup_escape_text(value.trim())).subtitle_selectable(true).activatable(false).build();
            row.set_subtitle_lines(0);
            list.append(&row);
        };
        add(t("Title"), &self.book.title);
        add(t("Author"), &self.book.author);
        add(t("Publisher"), &self.book.publisher);
        add(t("Language"), &self.book.language);
        add(t("Description"), &{
            let all = self.book.description.trim();
            let mut d: String = all.chars().take(800).collect();
            if d.len() < all.len() {
                d.push('…');
            }
            d
        });
        add(t("Chapters"), &self.book.chapters.len().to_string());
        add(t("File name"), &self.name);
        if let Ok(m) = std::fs::metadata(&self.path) {
            add(t("Size"), &crate::ui::util::size(m.len()));
        }
        add(t("Scripts"), t("Never run: DocCtrl shows the book's text and pictures only"));
        crate::ui::actions::fit(&list);
    }

    /// The cover (the first picture) for Recent.
    fn make_thumbnail(&self) {
        if !settings::load().remember_recents {
            return;
        }
        let path = recents::thumb_path(&self.uri);
        if path.exists() {
            return;
        }
        let first = self.book.chapters.iter().flat_map(|c| c.blocks.iter()).find_map(|b| if let Block::Picture(src, _) = b { self.book.pictures.get(src).filter(|b| picsize::opens(b, picsize::OWN)).cloned() } else { None });
        if let Some(bytes) = first {
            let uri = self.uri.clone();
            rt::spawn_local(async move {
                let ok = rt::thread(move || {
                    let tex = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()?;
                    recents::save_thumb(&uri, &tex.save_to_png_bytes()).then_some(())
                })
                .await;
                if ok.is_some() {
                    crate::events::emit(crate::events::Event::Recents);
                }
            });
        }
    }
}
