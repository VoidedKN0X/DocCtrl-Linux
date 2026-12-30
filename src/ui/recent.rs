// SPDX-License-Identifier: GPL-3.0-only
//! Recent: the documents you opened, newest first, each with a picture of its first page, where
//! you were and how far that is. Tap to carry on reading.

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::data::{recents, settings};
use crate::doc::Kind;
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::ui::home::tab_title;
use crate::ui::widgets::*;
use crate::ui::window::Window;

/// Asks for a document to open (the file chooser).
pub fn pick(win: &Window) {
    crate::data::lock::expect_return();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let all = gtk::FileFilter::new();
    all.set_name(Some(t("Documents")));
    for m in ["application/pdf", "application/epub+zip", "application/vnd.comicbook+zip", "application/x-cbz", "application/vnd.comicbook-rar", "application/x-cbr", "application/x-cb7", "image/*"] {
        all.add_mime_type(m);
    }
    for p in ["*.pdf", "*.epub", "*.cbz", "*.cbr", "*.cb7", "*.cbt"] {
        all.add_pattern(p);
    }
    filters.append(&all);
    let d = gtk::FileDialog::builder().title(t("Open a document")).modal(true).filters(&filters).default_filter(&all).build();
    let w = win.clone();
    d.open(Some(win.widget()), gio::Cancellable::NONE, move |r| {
        if let Ok(file) = r {
            crate::ui::reader::open_file(&w, &file, None);
        }
    });
}

fn when(ms: i64) -> String {
    let day = crate::ui::util::day_of(ms);
    let now = crate::ui::util::day_of(crate::data::paths::now_ms());
    if day == now {
        return t("Today").to_string();
    }
    if day == crate::ui::util::day_of(crate::data::paths::now_ms() - 86_400_000) {
        return t("Yesterday").to_string();
    }
    crate::ui::util::date_long(day.0, day.1, day.2)
}

/// The small picture of a document: its first page, or its kind's icon.
pub fn thumb(uri: &str, kind: Kind) -> gtk::Widget {
    // A 52 × 68 frame; the page picture lies over it instead of sizing it (a picture asks for its
    // texture's own size, which made the row's thumbnail as large as the page preview).
    let frame = gtk::Overlay::builder().css_classes(["doc-thumb"]).halign(gtk::Align::Start).valign(gtk::Align::Center).overflow(gtk::Overflow::Hidden).build();
    let space = gtk::Box::builder().width_request(52).height_request(68).build();
    frame.set_child(Some(&space));
    match recents::load_thumb(uri).and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok()) {
        Some(tex) => {
            frame.add_overlay(&gtk::Picture::builder().paintable(&tex).content_fit(gtk::ContentFit::Cover).build());
        }
        None => {
            let i = icon(kind.icon(), 24, &["dim-label"]);
            frame.add_overlay(&i);
        }
    }
    frame.upcast()
}

fn progress(r: &recents::Recent) -> String {
    match Kind::from_name(&r.kind) {
        Kind::Epub => f("Chapter {n} of {total}", &[("n", &(r.page + 1)), ("total", &r.pages.max(1))]),
        Kind::Image => t("Picture").to_string(),
        _ => f("Page {n} of {total}", &[("n", &(r.page + 1)), ("total", &r.pages.max(1))]),
    }
}

fn row(win: &Window, r: &recents::Recent) -> gtk::Widget {
    let kind = Kind::from_name(&r.kind);
    let card = hbox(14);
    card.add_css_class("recent-card");
    card.append(&thumb(&r.uri, kind));
    let col = vbox(4);
    col.set_valign(gtk::Align::Center);
    col.set_hexpand(true);
    let name = if r.name.is_empty() { gio::File::for_uri(&r.uri).basename().map(|b| b.to_string_lossy().to_string()).unwrap_or_default() } else { r.name.clone() };
    col.append(&gtk::Label::builder().label(&name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["recent-name"]).build());
    let gone = gio::File::for_uri(&r.uri).path().is_some_and(|p| !p.exists());
    let sub = if gone { t("No longer there").to_string() } else { format!("{} · {}", progress(r), when(r.opened)) };
    col.append(&gtk::Label::builder().label(&sub).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label"]).build());
    if r.pages > 1 && kind != Kind::Image {
        let bar = gtk::ProgressBar::builder().fraction(((r.page + 1) as f64 / r.pages as f64).clamp(0.0, 1.0)).css_classes(["recent-progress"]).margin_top(4).build();
        col.append(&bar);
    }
    card.append(&col);
    let more = gtk::Button::builder().icon_name("view-more-symbolic").css_classes(["flat", "circular"]).valign(gtk::Align::Center).tooltip_text(t("More")).build();
    card.append(&more);
    let button = gtk::Button::builder().child(&card).css_classes(["recent-button"]).build();
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    // A button takes the tap on its way in, so before the ⋮ button inside it: its turn comes after.
    for c in button.observe_controllers().iter::<gtk::glib::Object>().flatten() {
        if let Ok(g) = c.downcast::<gtk::GestureClick>() {
            g.set_propagation_phase(gtk::PropagationPhase::Bubble);
        }
    }
    if gone {
        button.add_css_class("dim");
    }
    let (w, rec) = (win.clone(), r.clone());
    button.connect_clicked(move |_| {
        if gio::File::for_uri(&rec.uri).path().is_some_and(|p| !p.exists()) {
            w.toast(t("This document isn't there any more"));
            return;
        }
        crate::ui::reader::open_recent(&w, &rec);
    });
    let (w, rec) = (win.clone(), r.clone());
    more.connect_clicked(move |_| {
        let (d, list) = crate::ui::actions::sheet(&w, Some(&name));
        if let Some(p) = gio::File::for_uri(&rec.uri).path().filter(|p| p.exists()) {
            let w2 = w.clone();
            crate::ui::actions::sheet_row(&d, &list, t("Open with…"), Some(t("Hand it to another app")), "document-send-symbolic", move || crate::ui::actions::open_with(&w2, &p));
        }
        let uri = rec.uri.clone();
        crate::ui::actions::sheet_row(&d, &list, t("Remove from Recent"), Some(t("Its place and bookmarks are forgotten; the file stays")), "user-trash-symbolic", move || {
            recents::remove(&uri);
            events::emit(Event::Recents);
        });
    });
    button.upcast()
}

fn build(win: &Window, col: &gtk::Box) {
    let w = win.clone();
    let open = square_button("document-open-symbolic", t("Open a document"), move || pick(&w));
    col.append(&tab_title(t("Recent"), &[open.upcast()]));
    let body = column();
    body.set_margin_top(0);
    body.set_margin_bottom(98);
    col.append(&body);
    let s = settings::load();
    if !s.remember_recents {
        let w = win.clone();
        body.append(&message_view("document-open-recent-symbolic", t("Recent documents are off"), Some(t("DocCtrl doesn't remember what you open. Turn it on in Settings to come back to where you were.")), Some((t("Open a document"), Box::new(move || pick(&w))))));
        return;
    }
    let list = recents::list();
    // An empty list is not the same as one that can't be read.
    let locked = recents::locked();
    if let Some(why) = (locked || list.is_empty()).then(|| crate::ui::backup_whole::why_empty(&recents::path(), locked && crate::data::sealed::silent())).flatten() {
        // ("Open a document" stands at the top as well.)
        let again = (locked && crate::data::sealed::silent()).then(|| (t("Try again"), Box::new(crate::data::sealed::try_now) as Box<dyn Fn()>));
        let w = win.clone();
        let action = again.unwrap_or_else(|| (t("Open a document"), Box::new(move || pick(&w))));
        body.append(&message_view("document-open-recent-symbolic", t("Your recent documents can't be shown"), Some(why), Some(action)));
        if list.is_empty() {
            return;
        }
    } else if list.is_empty() {
        let w = win.clone();
        body.append(&message_view("x-office-document-symbolic", t("Nothing read yet"), Some(t("Open a PDF, an e-book or a comic and it shows here, with the page you were on.")), Some((t("Open a document"), Box::new(move || pick(&w))))));
        return;
    }
    let cards = vbox(10);
    for r in &list {
        cards.append(&row(win, r));
    }
    body.append(&cards);
}

pub fn view(win: &Window) -> gtk::Widget {
    let col = vbox(0);
    build(win, &col);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&adw::Clamp::builder().maximum_size(720).child(&col).build()).build();
    for e in [Event::Recents, Event::Settings] {
        let (w, c) = (win.clone(), col.clone());
        events::on(e, &col, move || {
            clear(&c);
            build(&w, &c);
        });
    }
    let _ = glib::Priority::DEFAULT;
    sc.upcast()
}
