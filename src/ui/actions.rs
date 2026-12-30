// SPDX-License-Identifier: GPL-3.0-only
//! Bottom sheets, a one-line text dialog, "Open with" and "Save a copy".

use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

/// A bottom sheet with a title and rows (CtrlBottomSheet + GroupRow).
pub fn sheet(win: &Window, title: Option<&str>) -> (adw::Dialog, gtk::ListBox) {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_bottom(16).build();
    let d = adw::Dialog::builder().content_width(sheet_width(win.widget(), 480)).build();
    if let Some(t) = title {
        d.set_title(t);
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&list).build();
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
    let l2 = list.clone();
    glib::idle_add_local_once(move || fit(&l2));
    // (Again when the phone is turned: the height it had upright is more than there is on its side.)
    let l2 = list.downgrade();
    crate::ui::fit::when_sized(&sc, move |_, _| {
        if let Some(l) = l2.upgrade() {
            fit(&l);
        }
    });
    (d, list)
}

/// Makes a sheet as tall as its rows (up to a limit, and no taller than the window has room for), after rows were added.
pub fn fit(list: &gtk::ListBox) {
    let (_, nat, _, _) = list.measure(gtk::Orientation::Vertical, 456);
    if let Some(sc) = list.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() {
        let room = sc.root().map_or(0, |r| r.height());
        let most = if room > 0 { (room - 160).clamp(0, 560) } else { 560 };
        sc.set_min_content_height((nat + 16).min(most));
    }
}

pub fn sheet_row(d: &adw::Dialog, list: &gtk::ListBox, title: &str, sub: Option<&str>, icon_name: &str, on: impl Fn() + 'static) -> adw::ActionRow {
    let d = d.clone();
    let r = action_row(title, sub, Some(icon_name), move || {
        d.close();
        on();
    });
    list.append(&r);
    r
}

/// A one-line text dialog; [valid] enables the confirm button.
pub fn text_dialog(win: &Window, title: &str, body: Option<&str>, initial: &str, label: &str, confirm_label: &str, valid: impl Fn(&str) -> bool + 'static, on: impl Fn(String) + 'static) -> adw::EntryRow {
    let d = adw::AlertDialog::new(Some(title), body);
    let e = adw::EntryRow::builder().title(label).text(initial).build();
    crate::ui::hint::fits(&e);
    let lb = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    lb.append(&e);
    d.set_extra_child(Some(&lb));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_response_enabled("ok", valid(initial));
    let valid = Rc::new(valid);
    let (d2, v2) = (d.clone(), valid.clone());
    e.connect_changed(move |e| {
        d2.set_response_enabled("ok", v2(&e.text()));
    });
    let d3 = d.clone();
    e.connect_entry_activated(move |e| {
        if d3.is_response_enabled("ok") {
            d3.emit_by_name::<()>("response", &[&"ok"]);
            d3.close();
            let _ = e;
        }
    });
    let e2 = e.clone();
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            let t = e2.text().to_string();
            if valid(&t) {
                on(t);
            }
        }
    });
    d.present(Some(win.widget()));
    e.grab_focus();
    e
}

/// The file's type, as the desktop knows it.
pub fn content_type(path: &Path) -> String {
    gio::File::for_path(path).query_info("standard::content-type", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok().and_then(|i| i.content_type()).map(|s| s.to_string()).unwrap_or_else(|| "application/octet-stream".into())
}

/// "Open with": the other apps that open this kind of file. Phosh has no share sheet, so this is
/// also how a document is handed to another app. The app starts outside DocCtrl's sandbox.
pub fn open_with(win: &Window, path: &Path) {
    let ty = content_type(path);
    let apps = crate::data::defaults::others_for(&ty);
    let (d, list) = sheet(win, Some(t("Open with")));
    if apps.is_empty() {
        let l = label(t("No other app on this phone opens this kind of file."), &["dim-label"]);
        l.set_margin_start(12);
        l.set_margin_end(12);
        l.set_margin_top(12);
        l.set_margin_bottom(12);
        list.append(&l);
    }
    let uri = gio::File::for_path(path).uri().to_string();
    for a in apps {
        let (id, name) = (a.id().map(|s| s.to_string()).unwrap_or_default(), a.display_name().to_string());
        let (w, uri, d2, n2) = (win.clone(), uri.clone(), d.clone(), name.clone());
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&name)).activatable(true).build();
        let img = match a.icon() {
            Some(icon) => gtk::Image::from_gicon(&icon),
            None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
        };
        img.set_pixel_size(36);
        r.add_prefix(&img);
        r.connect_activated(move |_| {
            d2.close();
            crate::data::lock::expect_return();
            if !crate::sandbox::open_with(&id, &uri) {
                w.toast(&f("Couldn't open it with {app}", &[("app", &n2)]));
            }
        });
        list.append(&r);
    }
    let l2 = list.clone();
    glib::idle_add_local_once(move || fit(&l2));
}

/// Saves a copy of [path] (or, with [write], whatever it writes) to a file you choose.
pub fn save_copy(win: &Window, suggested: &str, write: Rc<dyn Fn(std::path::PathBuf) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>>) {
    crate::data::lock::expect_return();
    let d = gtk::FileDialog::builder().initial_name(suggested).modal(true).title(t("Save a copy")).build();
    let w = win.clone();
    d.save(Some(win.widget()), gio::Cancellable::NONE, move |res| {
        let Ok(file) = res else { return };
        let Some(p) = file.path() else {
            w.toast(t("Couldn't save the file"));
            return;
        };
        let (w, write) = (w.clone(), write.clone());
        crate::rt::spawn_local(async move {
            match write(p).await {
                Ok(()) => w.toast(t("Saved")),
                Err(e) if !e.is_empty() => w.toast(&f("Couldn't save the file: {reason}", &[("reason", &e)])),
                Err(_) => w.toast(t("Couldn't save the file")),
            }
        });
    });
}
