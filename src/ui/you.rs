// SPDX-License-Identifier: GPL-3.0-only
//! You (YouScreen.kt), opened from the profile picture on every tab. DocCtrl has no accounts, so the
//! card at the top is this phone. Then Settings, and the About section every Ctrl app ends with.

use adw::prelude::*;

use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/DocCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/DocCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

/// For checking screens on a device (DOCCTRL_PAGE).
pub fn open_named(w: &Window, name: &str) {
    match name {
        "you" => w.push(&page(w)),
        "toast" => w.toast("A message that is long enough to wrap over two lines"),
        "settings" => w.push(&crate::ui::settings::page(w)),
        "settings:end" | "settings:middle" => {
            let p = crate::ui::settings::page(w);
            w.push(&p);
            let end = name == "settings:end";
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                let mut c = p.child();
                while let Some(x) = c {
                    if let Ok(s) = x.clone().downcast::<gtk::ScrolledWindow>() {
                        let a = s.vadjustment();
                        a.set_value(if end { a.upper() } else { a.upper() * 0.4 });
                        break;
                    }
                    c = x.first_child().or_else(|| x.last_child());
                }
            });
        }
        "lockon" => crate::ui::lock::enable(w),
        "lockoff" => crate::ui::lock::disable(w),
        "library" => w.select_tab("library"),
        n if n.starts_with("open:") => crate::ui::reader::open_file(w, &gtk::gio::File::for_path(&n[5..]), None),
        _ => {}
    }
}

fn device_name() -> String {
    // The phone's name as the system knows it (hostnamectl's pretty name), else its model.
    let pretty = std::fs::read_to_string("/etc/machine-info").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_HOSTNAME=").map(|v| v.trim_matches('"').to_string())));
    let model = std::fs::read_to_string("/proc/device-tree/model").ok().map(|s| s.trim_matches(char::from(0)).trim().to_string());
    pretty.filter(|s| !s.is_empty()).or(model.filter(|s| !s.is_empty())).unwrap_or_else(|| t("This phone").to_string())
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let col = column();
    let card = hbox(16);
    card.set_margin_top(10);
    card.set_margin_bottom(14);
    card.set_margin_start(4);
    let tile = gtk::Box::builder().css_classes(["avatar-tile"]).hexpand(false).valign(gtk::Align::Center).build();
    let i = icon("docctrl-phone-symbolic", 30, &[]);
    i.set_hexpand(true);
    tile.append(&i);
    // A 68 square: the spare width goes to the name, not the tile.
    tile.set_hexpand(false);
    card.append(&tile);
    let who = vbox(4);
    who.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder().label(device_name()).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-2"]).build();
    who.append(&name);
    who.append(&label(t("Offline · nothing leaves this phone"), &["mono", "dim-label"]));
    card.append(&who);
    col.append(&card);

    let g = group(Some(t("App")), None);
    let w = win.clone();
    g.add(&nav_row(t("Settings"), Some(t("Reading, library, default app, privacy and backup")), Some("docctrl-tune-symbolic"), move || w.push(&crate::ui::settings::page(&w))));
    col.append(&g);

    let g = group(Some(t("About")), None);
    let w = win.clone();
    g.add(&nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("docctrl-bug-symbolic"), move || open_uri(w.widget(), ISSUES_URL)));
    let w = win.clone();
    g.add(&nav_row(t("Source code"), Some("github.com/VoidedKN0X/DocCtrl-Linux"), Some("docctrl-code-symbolic"), move || open_uri(w.widget(), REPO_URL)));
    let w = win.clone();
    let lic = action_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("docctrl-gavel-symbolic"), move || open_uri(w.widget(), LICENCE_URL));
    lic.add_suffix(&gtk::Label::builder().label("GPL-3.0").css_classes(["mono", "dim-label"]).build());
    g.add(&lic);
    col.append(&g);

    let foot = vbox(12);
    foot.set_margin_top(18);
    let w = win.clone();
    foot.append(&wide_button("docctrl-heart-symbolic", t("Support DocCtrl"), true, move || open_uri(w.widget(), SPONSOR_URL)));
    let badges = gtk::Label::builder().label(t("Google-free · Telemetry-free · arm64").to_uppercase()).justify(gtk::Justification::Center).wrap(true).css_classes(["footer-badges"]).build();
    foot.append(&badges);
    foot.append(&gtk::Label::builder().label(f("DocCtrl {version} · VKNXWorks", &[("version", &env!("CARGO_PKG_VERSION"))])).wrap(true).justify(gtk::Justification::Center).css_classes(["mono", "dim-label"]).build());
    col.append(&foot);

    // A close button and a mono PROFILE label in the middle, like every Ctrl app's profile page.
    let tv = adw::ToolbarView::new();
    let bar = BackBar::bare("window-close-symbolic", t("Close"), None);
    let head = ctrl_label(t("Profile"));
    head.set_xalign(0.5);
    bar.hb.set_title_widget(Some(&head));
    // As wide as the close button, so the label sits in the middle.
    bar.pack_end(&gtk::Box::builder().width_request(44).build());
    tv.add_top_bar(&bar.hb);
    tv.set_content(Some(&scrolled(&col)));
    adw::NavigationPage::builder().title(t("You")).tag("you").child(&tv).build()
}
