// SPDX-License-Identifier: GPL-3.0-only
//! All pages as small pictures in a grid; tap one to go there. The grid only draws the pages it
//! shows, so it stays quick with thousands of pages.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::doc::pool::{self, JobKey};
use crate::i18n::t;
use crate::ui::reader::Reader;
use crate::ui::render;
use crate::ui::widgets::*;

const CELL_W: i32 = 104;

pub fn open(r: &Rc<Reader>) {
    let n = r.pages();
    let rot = r.view().state().rot;
    let current = r.view().current_page();
    let model = gtk::StringList::new(&[]);
    let names: Vec<String> = (0..n).map(|i| i.to_string()).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    model.splice(0, 0, &refs);
    // Cells showing a page now: page -> picture.
    let bound: Rc<RefCell<HashMap<usize, gtk::Picture>>> = Rc::new(RefCell::new(HashMap::new()));
    let render = r.render().clone();
    let queued = Rc::new(std::cell::Cell::new(false));
    let ask = {
        let (bound, render, queued) = (bound.clone(), render.clone(), queued.clone());
        Rc::new(move || {
            if queued.replace(true) {
                return;
            }
            let (bound, render, queued) = (bound.clone(), render.clone(), queued.clone());
            glib::idle_add_local_once(move || {
                queued.set(false);
                let mut pages: Vec<usize> = bound.borrow().keys().copied().collect();
                pages.sort();
                render.want(render::GRID, pages.into_iter().map(|p| JobKey::Preview { page: p as u32, rot }).collect());
            });
        })
    };
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("item");
        let b = vbox(6);
        b.add_css_class("thumb-cell");
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).css_classes(["thumb"]).halign(gtk::Align::Center).build();
        let l = gtk::Label::builder().css_classes(["mono", "dim-label"]).build();
        b.append(&pic);
        b.append(&l);
        item.set_child(Some(&b));
    });
    let (sizes, bound2, render2, ask2, weak) = (r.sizes().to_vec(), bound.clone(), render.clone(), ask.clone(), Rc::downgrade(r));
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("item");
        let Some(p) = item.item().and_downcast::<gtk::StringObject>().and_then(|s| s.string().parse::<usize>().ok()) else { return };
        let b = item.child().and_downcast::<gtk::Box>().expect("cell");
        let pic = b.first_child().and_downcast::<gtk::Picture>().expect("picture");
        let l = pic.next_sibling().and_downcast::<gtk::Label>().expect("label");
        let (w, h) = pool::turned(sizes[p], rot);
        pic.set_size_request(CELL_W, ((CELL_W as f64 * h / w).round() as i32).clamp(40, CELL_W * 2));
        pic.set_paintable(render2.get(&JobKey::Preview { page: p as u32, rot }).as_ref());
        l.set_label(&weak.upgrade().map(|r| r.page_label(p)).unwrap_or_else(|| (p + 1).to_string()));
        if p == current { b.add_css_class("current") } else { b.remove_css_class("current") }
        bound2.borrow_mut().insert(p, pic);
        ask2();
    });
    let (bound2, ask2) = (bound.clone(), ask.clone());
    factory.connect_unbind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("item");
        if let Some(p) = item.item().and_downcast::<gtk::StringObject>().and_then(|s| s.string().parse::<usize>().ok()) {
            bound2.borrow_mut().remove(&p);
            ask2();
        }
    });
    let grid = gtk::GridView::builder().model(&gtk::NoSelection::new(Some(model))).factory(&factory).min_columns(2).max_columns(12).single_click_activate(true).css_classes(["page-grid"]).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&grid).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(t("All pages"), None).hb);
    tv.set_content(Some(&sc));
    let page = adw::NavigationPage::builder().title(t("All pages")).tag("pages").child(&tv).build();
    let (weak, win) = (Rc::downgrade(r), r.window().clone());
    grid.connect_activate(move |_, pos| {
        if let Some(r) = weak.upgrade() {
            win.nav().pop();
            r.go_to(pos as usize);
        }
    });
    // Pictures arriving go straight into their cells.
    let (bound2, render2) = (bound.clone(), render.clone());
    let id = render.listen(move |k| {
        if let JobKey::Preview { page, rot: kr } = k {
            if kr == rot {
                if let Some(pic) = bound2.borrow().get(&(page as usize)) {
                    pic.set_paintable(render2.get(&k).as_ref());
                }
            }
        }
    });
    let render2 = render.clone();
    page.connect_hidden(move |_| {
        render2.unlisten(id);
        render2.want(render::GRID, vec![]);
    });
    r.window().push(&page);
    let g2 = grid.clone();
    glib::idle_add_local_once(move || {
        g2.scroll_to(current as u32, gtk::ListScrollFlags::NONE, None);
    });
}
