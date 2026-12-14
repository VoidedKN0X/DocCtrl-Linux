// SPDX-License-Identifier: GPL-3.0-only
//! The document's contents (its outline), your bookmarks and the notes in it, in one sheet.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::doc::Target;
use crate::doc::pdf::{Note, OutlineItem};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::reader::Reader;
use crate::ui::widgets::*;

fn sheet(r: &Reader, stack: &adw::ViewStack) -> adw::Dialog {
    let d = adw::Dialog::builder().content_width(520).content_height(640).title(t("Contents")).build();
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    // Icon above its name: the three names fit a phone in every language.
    let sw = adw::ViewSwitcher::builder().stack(stack).policy(adw::ViewSwitcherPolicy::Narrow).build();
    hb.set_title_widget(Some(&sw));
    tv.add_top_bar(&hb);
    tv.set_content(Some(stack));
    d.set_child(Some(&tv));
    d.present(Some(r.window().widget()));
    d
}

fn empty(icon_name: &str, title: &str, body: &str) -> gtk::Widget {
    message_view(icon_name, title, Some(body), None).upcast()
}

fn list_scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(child).build()
}

pub fn open(r: &Rc<Reader>) {
    let stack = adw::ViewStack::new();
    let d = sheet(r, &stack);
    if r.info().is_some() {
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        holder.append(&spinner());
        stack.add_titled_with_icon(&holder, Some("contents"), t("Contents"), "view-list-symbolic");
        let (info, weak, d2) = (r.info().cloned().expect("info"), Rc::downgrade(r), d.clone());
        rt::spawn_local(async move {
            let items = info.outline().await;
            let Some(r) = weak.upgrade() else { return };
            clear(&holder);
            if items.is_empty() {
                holder.append(&empty("view-list-symbolic", t("No contents"), t("This document has no table of contents. Use All pages or Go to page instead.")));
            } else {
                holder.append(&contents_list(&r, &d2, items));
            }
        });
    }
    stack.add_titled_with_icon(&bookmarks_list(r, &d), Some("bookmarks"), t("Bookmarks"), "user-bookmarks-symbolic");
    if r.info().is_some() {
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        holder.append(&spinner());
        stack.add_titled_with_icon(&holder, Some("notes"), t("Notes"), "document-edit-symbolic");
        let loaded = std::cell::Cell::new(false);
        let (weak, d2, h2) = (Rc::downgrade(r), d.clone(), holder.clone());
        // Reading every page's notes takes a moment on long documents: only when asked.
        stack.connect_visible_child_name_notify(move |s| {
            if s.visible_child_name().as_deref() != Some("notes") || loaded.replace(true) {
                return;
            }
            let (weak, d2, holder) = (weak.clone(), d2.clone(), h2.clone());
            rt::spawn_local(async move {
                let Some(info) = weak.upgrade().and_then(|r| r.info().cloned()) else { return };
                let notes = info.notes().await;
                let Some(r) = weak.upgrade() else { return };
                clear(&holder);
                if notes.is_empty() {
                    holder.append(&empty("document-edit-symbolic", t("No notes"), t("Comments and highlights other people left in the document show here.")));
                } else {
                    holder.append(&notes_list(&r, &d2, notes));
                }
            });
        });
    }
}

fn contents_list(r: &Rc<Reader>, d: &adw::Dialog, items: Vec<OutlineItem>) -> gtk::Widget {
    // A list view: outlines can have thousands of entries.
    let store = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
    for it in items {
        store.append(&glib::BoxedAnyObject::new(it));
    }
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let row = hbox(12);
        row.add_css_class("outline-row");
        let title = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).hexpand(true).build();
        let page = gtk::Label::builder().css_classes(["mono", "dim-label"]).valign(gtk::Align::Center).build();
        row.append(&title);
        row.append(&page);
        item.set_child(Some(&row));
    });
    let weak = Rc::downgrade(r);
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else { return };
        let it = obj.borrow::<OutlineItem>();
        let row = item.child().and_downcast::<gtk::Box>().expect("row");
        let title = row.first_child().and_downcast::<gtk::Label>().expect("title");
        let page = title.next_sibling().and_downcast::<gtk::Label>().expect("page");
        title.set_label(if it.title.is_empty() { "—" } else { &it.title });
        row.set_margin_start(16 + 18 * it.depth.min(6) as i32);
        if it.depth == 0 { title.add_css_class("outline-top") } else { title.remove_css_class("outline-top") }
        let label = match (&it.target, weak.upgrade()) {
            (Target::Page { page, .. }, Some(r)) => r.page_label(*page),
            _ => String::new(),
        };
        page.set_label(&label);
    });
    let sel = gtk::NoSelection::new(Some(store.clone()));
    let lv = gtk::ListView::builder().model(&sel).factory(&factory).single_click_activate(true).css_classes(["navigation-sidebar", "outline-list"]).build();
    let (weak, d) = (Rc::downgrade(r), d.clone());
    lv.connect_activate(move |_, pos| {
        let Some(obj) = store.item(pos).and_downcast::<glib::BoxedAnyObject>() else { return };
        let target = obj.borrow::<OutlineItem>().target.clone();
        d.close();
        if let Some(r) = weak.upgrade() {
            r.follow(&target);
        }
    });
    list_scroller(&lv).upcast()
}

fn bookmarks_list(r: &Rc<Reader>, d: &adw::Dialog) -> gtk::Widget {
    let marks = r.bookmarks();
    if marks.is_empty() {
        let b = vbox(0);
        b.append(&empty("user-bookmarks-symbolic", t("No bookmarks"), t("Use Bookmark this page in the menu to mark a page and come back to it here.")));
        return b.upcast();
    }
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_top(8).margin_bottom(16).valign(gtk::Align::Start).build();
    for b in marks {
        let (weak, d2, page) = (Rc::downgrade(r), d.clone(), b.page);
        let row = action_row(&b.title, Some(&f("Page {n}", &[("n", &r.page_label(b.page))])), Some("user-bookmarks-symbolic"), move || {
            d2.close();
            if let Some(r) = weak.upgrade() {
                r.go_to(page);
            }
        });
        let rm = gtk::Button::builder().icon_name("user-trash-symbolic").css_classes(["flat"]).tooltip_text(t("Remove bookmark")).valign(gtk::Align::Center).build();
        let (weak, list2, row2) = (Rc::downgrade(r), list.clone(), row.clone());
        rm.connect_clicked(move |_| {
            if let Some(r) = weak.upgrade() {
                r.remove_bookmark(page);
                list2.remove(&row2);
            }
        });
        row.add_suffix(&rm);
        list.append(&row);
    }
    list_scroller(&list).upcast()
}

pub fn note_kind(k: &str) -> &'static str {
    match k {
        "Text" => t("Note"),
        "FreeText" => t("Text box"),
        "Highlight" => t("Highlight"),
        "Underline" => t("Underline"),
        "Squiggly" => t("Squiggly underline"),
        "StrikeOut" => t("Strikethrough"),
        "Stamp" => t("Stamp"),
        "Ink" => t("Drawing"),
        "FileAttachment" => t("Attached file"),
        "Sound" => t("Sound"),
        _ => t("Comment"),
    }
}

fn notes_list(r: &Rc<Reader>, d: &adw::Dialog, notes: Vec<Note>) -> gtk::Widget {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_top(8).margin_bottom(16).valign(gtk::Align::Start).build();
    for n in notes {
        let title = if n.author.is_empty() { note_kind(n.kind).to_string() } else { format!("{} · {}", n.author, note_kind(n.kind)) };
        let body: String = n.contents.chars().take(240).collect();
        let (weak, d2, page, area) = (Rc::downgrade(r), d.clone(), n.page, n.area);
        let row = action_row(&title, Some(&body), Some("document-edit-symbolic"), move || {
            d2.close();
            if let Some(r) = weak.upgrade() {
                r.view().show_rect(page, &area);
            }
        });
        row.add_suffix(&gtk::Label::builder().label(r.page_label(n.page)).css_classes(["mono", "dim-label"]).build());
        list.append(&row);
    }
    list_scroller(&list).upcast()
}

/// A note tapped on the page: who wrote it and what it says.
pub fn show_note(r: &Rc<Reader>, n: &Note) {
    let title = if n.author.is_empty() { note_kind(n.kind).to_string() } else { n.author.clone() };
    let d = adw::AlertDialog::new(Some(&title), Some(&n.contents));
    d.add_responses(&[("close", t("Close"))]);
    d.present(Some(r.window().widget()));
}
