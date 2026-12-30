// SPDX-License-Identifier: GPL-3.0-only
//! Library: the PDFs, e-books and comics in your Documents and Downloads folders (and folders you
//! add in Settings), newest first or by name, with a search box.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::settings;
use crate::doc::Kind;
use crate::events::{self, Event};
use crate::i18n::{f, plural, t};
use crate::rt;
use crate::ui::home::tab_title;
use crate::ui::widgets::*;
use crate::ui::window::Window;

const MAX_FILES: usize = 5000;
const SHOWN: usize = 1500;

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: i64,
}

/// The folders the library reads.
pub fn folders() -> Vec<PathBuf> {
    let s = settings::load();
    let mut v = vec![];
    if s.use_xdg_folders {
        for d in [glib::UserDirectory::Documents, glib::UserDirectory::Downloads] {
            if let Some(p) = glib::user_special_dir(d) {
                if p != glib::home_dir() {
                    v.push(p);
                }
            }
        }
    }
    v.extend(s.extra_folders.iter().map(PathBuf::from));
    v.dedup();
    v
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<Item>) {
    if depth > 5 || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk(&e.path(), depth + 1, out);
        } else if let Some(kind) = crate::doc::listed(&name) {
            let m = e.metadata().ok();
            let modified = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
            out.push(Item { path: e.path(), name, kind, size: m.map(|m| m.len()).unwrap_or(0), modified });
            if out.len() >= MAX_FILES {
                return;
            }
        }
    }
}

pub fn scan(dirs: Vec<PathBuf>) -> Vec<Item> {
    let mut out = vec![];
    for d in dirs {
        walk(&d, 0, &mut out);
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

struct State {
    items: Vec<Item>,
    query: String,
    by_name: bool,
}

fn item_row(win: &Window, it: &Item) -> gtk::Widget {
    let folder = it.path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let when = crate::ui::util::local(it.modified).map(|d| crate::ui::util::date_long(d.year(), d.month() as u32, d.day_of_month() as u32)).unwrap_or_default();
    let r = row(&it.name, Some(&format!("{folder} · {} · {when}", crate::ui::util::size(it.size))), Some(it.kind.icon()));
    r.set_activatable(true);
    r.set_title_lines(2);
    r.set_subtitle_lines(2);
    let (w, p) = (win.clone(), it.path.clone());
    r.connect_activated(move |_| crate::ui::reader::open_file(&w, &gio::File::for_path(&p), None));
    r.upcast()
}

fn fill(win: &Window, list: &gtk::ListBox, count: &gtk::Label, st: &State) {
    while let Some(c) = list.first_child() {
        list.remove(&c);
    }
    let q = st.query.to_lowercase();
    let mut shown: Vec<&Item> = st.items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q)).collect();
    if st.by_name {
        shown.sort_by(|a, b| crate::doc::archive::natural_cmp(&a.name, &b.name));
    }
    count.set_label(&plural(shown.len() as i64, "{n} document", "{n} documents", &[]));
    for it in shown.iter().take(SHOWN) {
        list.append(&item_row(win, it));
    }
    list.set_visible(!shown.is_empty());
}

pub fn view(win: &Window) -> gtk::Widget {
    let col = vbox(0);
    let w = win.clone();
    let refresh = square_button("view-refresh-symbolic", t("Look again"), move || events::emit(Event::Library));
    let _ = w;
    let sort = gtk::ToggleButton::builder().icon_name("view-sort-ascending-symbolic").css_classes(["square-button"]).tooltip_text(t("Sort by name")).valign(gtk::Align::Center).build();
    col.append(&tab_title(t("Library"), &[sort.clone().upcast(), refresh.upcast()]));
    let body = column();
    body.set_margin_top(0);
    body.set_margin_bottom(98);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search by name")).build();
    crate::ui::hint::fits(&search);
    body.append(&search);
    let count = gtk::Label::builder().xalign(0.0).css_classes(["ctrl-label"]).margin_start(4).margin_top(6).build();
    body.append(&count);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let empty = vbox(0);
    body.append(&empty);
    col.append(&body);
    let st = Rc::new(RefCell::new(State { items: vec![], query: String::new(), by_name: false }));
    let load = {
        let (w, list, count, st, empty) = (win.clone(), list.clone(), count.clone(), st.clone(), empty.clone());
        Rc::new(move || {
            let dirs = folders();
            let (w, list, count, st, empty) = (w.clone(), list.clone(), count.clone(), st.clone(), empty.clone());
            count.set_label(t("Looking…"));
            rt::spawn_local(async move {
                let d2 = dirs.clone();
                let items = rt::thread(move || scan(d2)).await;
                st.borrow_mut().items = items;
                clear(&empty);
                if st.borrow().items.is_empty() {
                    let names: Vec<String> = dirs.iter().map(|d| d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| d.display().to_string())).collect();
                    let body = if names.is_empty() { t("No folders are in the library. Add one in Settings.").to_string() } else { f("No PDFs, e-books or comics in {folders}. Add other folders in Settings.", &[("folders", &names.join(", "))]) };
                    let w2 = w.clone();
                    empty.append(&message_view("folder-documents-symbolic", t("No documents found"), Some(&body), Some((t("Open a document"), Box::new(move || crate::ui::recent::pick(&w2))))));
                }
                fill(&w, &list, &count, &st.borrow());
            });
        })
    };
    {
        let (w, l2, c2, st2) = (win.clone(), list.clone(), count.clone(), st.clone());
        search.connect_search_changed(move |s| {
            st2.borrow_mut().query = s.text().to_string();
            fill(&w, &l2, &c2, &st2.borrow());
        });
        let (w, list, count, st) = (win.clone(), list.clone(), count.clone(), st.clone());
        sort.connect_toggled(move |b| {
            st.borrow_mut().by_name = b.is_active();
            fill(&w, &list, &count, &st.borrow());
        });
    }
    // Read when first shown, and again when asked or the folders change.
    let loaded = Rc::new(std::cell::Cell::new(false));
    {
        let (load, loaded) = (load.clone(), loaded.clone());
        col.connect_map(move |_| {
            if !loaded.replace(true) {
                load();
            }
        });
    }
    for e in [Event::Library, Event::Settings] {
        let (load, loaded) = (load.clone(), loaded.clone());
        events::on(e, &col, move || {
            if loaded.get() {
                load();
            }
        });
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&adw::Clamp::builder().maximum_size(720).child(&col).build()).build();
    sc.upcast()
}
