// SPDX-License-Identifier: GPL-3.0-only
//! Settings: reading, the library's folders, DocCtrl as the default viewer, appearance, privacy
//! and security with the app lock, and backing up and restoring the settings.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::ui::backup_whole;
use crate::data::backup::{self, BackupError};
use crate::data::settings::{self, LOCK_TIMEOUTS, TEXT_SIZES};
use crate::data::{defaults, fprint, lock, recents};
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::*;
use crate::ui::window::Window;

pub fn sub_page(title: &str, tag: &str, child: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(title, None).hb);
    tv.set_content(Some(child));
    adw::NavigationPage::builder().title(title).tag(tag).child(&tv).build()
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let col = column();
    build(win, &col);
    let page = sub_page(t("Settings"), "settings", &scrolled(&col));
    let (w, c) = (win.clone(), col.clone());
    page.connect_showing(move |_| {
        clear(&c);
        build(&w, &c);
    });
    let (w, c) = (win.clone(), col.clone());
    events::on(Event::Settings, &col, move || {
        let scroll = c.ancestor(gtk::ScrolledWindow::static_type()).and_then(|s| s.downcast::<gtk::ScrolledWindow>().ok()).map(|s| s.vadjustment().value());
        clear(&c);
        build(&w, &c);
        if let Some(v) = scroll {
            let c2 = c.clone();
            glib::idle_add_local_once(move || {
                if let Some(s) = c2.ancestor(gtk::ScrolledWindow::static_type()).and_then(|s| s.downcast::<gtk::ScrolledWindow>().ok()) {
                    s.vadjustment().set_value(v);
                }
            });
        }
    });
    page
}

/// A row that shows its current choice and picks another in a bottom sheet.
fn choice<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon_name: &str, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, n)| n.clone()).unwrap_or_default();
    let (w, title2) = (win.clone(), title.to_string());
    let on = Rc::new(on);
    nav_row(title, Some(&current), Some(icon_name), move || {
        let on = on.clone();
        choice_sheet(w.widget(), &title2, options.clone(), Some(selected.clone()), move |v| on(v));
    })
}

fn set(f: impl FnOnce(&mut settings::Settings)) {
    settings::update(f);
    events::emit(Event::Settings);
}

pub fn theme_name(k: &str) -> &'static str {
    match k {
        "light" => t("Light"),
        "dark" => t("Dark"),
        "black" => t("Pure black"),
        _ => t("Follow system"),
    }
}

pub fn lock_timeout_label(s: i64) -> &'static str {
    match s {
        0 => t("As soon as you leave the app"),
        60 => t("After 1 minute away"),
        300 => t("After 5 minutes away"),
        900 => t("After 15 minutes away"),
        3600 => t("After 1 hour away"),
        _ => t("Only when the app restarts"),
    }
}

pub fn colours_name(k: &str) -> &'static str {
    match k {
        "night" => t("Night"),
        "sepia" => t("Sepia"),
        "auto" => t("Night when the app is dark"),
        _ => t("Normal colours"),
    }
}

fn build(win: &Window, col: &gtk::Box) {
    let s = settings::load();
    let g = group(Some(t("Reading")), None);
    g.add(&choice(win, t("Fit documents to"), "zoom-fit-best-symbolic", vec![("width".to_string(), t("The screen's width").to_string()), ("page".to_string(), t("The whole page").to_string())], s.fit.clone(), |v| set(|s| s.fit = v)));
    g.add(&choice(win, t("Page colours"), "weather-clear-night-symbolic", settings::COLOURS.iter().map(|k| (k.to_string(), colours_name(k).to_string())).collect(), s.colours.clone(), |v| set(|s| s.colours = v)));
    g.add(&choice(win, t("Scrolling"), "view-continuous-symbolic", vec![("continuous".to_string(), t("Continuous, page after page").to_string()), ("single".to_string(), t("Page by page, swipe sideways").to_string())], s.scroll.clone(), |v| set(|s| s.scroll = v)));
    g.add(&switch_row(t("Keep the screen on"), Some(t("While a document is open")), Some("video-display-symbolic"), s.keep_screen_on, |on| set(|s| s.keep_screen_on = on)));
    g.add(&choice(win, t("E-book text size"), "format-text-bold-symbolic", TEXT_SIZES.iter().map(|n| (*n, format!("{n}%"))).collect(), s.text_size, |v| set(|s| s.text_size = v)));
    g.add(&switch_row(t("Serif font for e-books"), Some(t("Like a printed book; off for a plain sans-serif")), Some("font-x-generic-symbolic"), s.serif, |on| set(|s| s.serif = on)));
    col.append(&g);

    let g = group(Some(t("Library")), None);
    g.add(&switch_row(t("Documents and Downloads"), Some(t("Your Documents and Downloads folders and everything in them")), Some("folder-documents-symbolic"), s.use_xdg_folders, |on| set(|s| s.use_xdg_folders = on)));
    let w = win.clone();
    // The count, then the chevron.
    let folders = action_row(t("Library folders"), Some(t("Other folders with documents, e-books or comics")), Some("folder-symbolic"), move || folders_sheet(&w));
    folders.add_suffix(&gtk::Label::builder().label(s.extra_folders.len().to_string()).css_classes(["mono", "dim-label"]).build());
    folders.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    g.add(&folders);
    col.append(&g);

    let g = group(Some(t("Default app")), None);
    for books in [false, true] {
        let is = defaults::is_default(books);
        let r = row(
            if books { t("Use as default for e-books and comics") } else { t("Use as default for PDFs") },
            Some(match (books, is) {
                (false, true) => t("DocCtrl opens PDFs you tap in other apps"),
                (true, true) => t("DocCtrl opens EPUB books and comic book archives you tap in other apps"),
                (false, false) => t("Another app opens PDFs now. Tap to use DocCtrl"),
                (true, false) => t("Another app opens e-books and comics now. Tap to use DocCtrl"),
            }),
            Some(if books { "docctrl-book-symbolic" } else { "x-office-document-symbolic" }),
        );
        if is {
            r.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
        } else {
            r.set_activatable(true);
            let w = win.clone();
            r.connect_activated(move |_| {
                if !defaults::make_default(books) {
                    w.toast(t("Couldn't change the default app"));
                }
                events::emit(Event::Settings);
            });
        }
        g.add(&r);
    }
    col.append(&g);

    let g = group(Some(t("Appearance")), None);
    g.add(&choice(win, t("Theme"), "weather-clear-night-symbolic", crate::theme::CHOICES.iter().map(|(k, _)| (k.to_string(), theme_name(k).to_string())).collect(), s.theme.clone(), |c| {
        set(|s| s.theme = c.clone());
        crate::theme::apply(&c);
    }));
    g.add(&switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), None, s.wallpaper_colour, |on| {
        let s = settings::update(|s| s.wallpaper_colour = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    g.add(&switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), None, s.reduce_transparency, |on| {
        let s = settings::update(|s| s.reduce_transparency = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    col.append(&g);

    privacy_group(win, col, &s);
    backup_group(win, col);
}

/// Library folders: add one, or take one out.
fn folders_sheet(win: &Window) {
    let (d, list) = crate::ui::actions::sheet(win, Some(t("Library folders")));
    for p in settings::load().extra_folders {
        let r = row(&p, None, Some("folder-symbolic"));
        let p2 = p.clone();
        let rm = gtk::Button::builder().icon_name("list-remove-symbolic").css_classes(["flat"]).tooltip_text(t("Remove")).valign(gtk::Align::Center).build();
        let d2 = d.clone();
        rm.connect_clicked(move |_| {
            set(|s| s.extra_folders.retain(|x| *x != p2));
            d2.close();
        });
        r.add_suffix(&rm);
        list.append(&r);
    }
    let w = win.clone();
    crate::ui::actions::sheet_row(&d, &list, t("Add a folder"), Some(t("Its PDFs, e-books and comics show in Library")), "list-add-symbolic", move || {
        lock::expect_return();
        let fd = gtk::FileDialog::builder().modal(true).title(t("Add a folder")).build();
        fd.select_folder(Some(w.widget()), gio::Cancellable::NONE, move |r| {
            if let Some(p) = r.ok().and_then(|f| f.path()) {
                let p = p.to_string_lossy().to_string();
                set(|s| {
                    if !s.extra_folders.contains(&p) {
                        s.extra_folders.push(p);
                    }
                });
            }
        });
    });
}

/// What the file is made of, each with what is said when some of it couldn't be read.
fn made_of() -> [(std::path::PathBuf, &'static str); 1] {
    [(crate::data::settings::path(), t("Settings: some are back to what they were at the start. Check them."))]
}

/// False, with the reason shown, while something of it can't be opened.
fn can(win: &Window, title: &str) -> bool {
    backup_whole::can(win.widget(), title, &made_of(), false)
}

fn backup_group(win: &Window, col: &gtk::Box) {
    let g = group(Some(t("Back up and restore")), Some(t("Only DocCtrl's settings go in the file: no PIN, no keys, no recent documents and no bookmarks.")));
    let w = win.clone();
    g.add(&action_row(t("Save settings to a file"), Some(t("Reading, library folders, appearance and privacy options")), Some("docctrl-download-symbolic"), move || {
        if !can(&w, t("No file was written")) {
            return;
        }
        lock::expect_return();
        let d = gtk::FileDialog::builder().initial_name(format!("docctrl-settings-{}.json", crate::ui::util::today_iso())).modal(true).build();
        let w2 = w.clone();
        d.save(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let now = glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default();
            let text = backup::export(&settings::load(), &now);
            if !can(&w2, t("No file was written")) {
                return;
            }
            let ok = file.path().is_some_and(|p| crate::data::save_as::write(&p, text.as_bytes()).is_ok());
            if ok && backup_whole::said_missing(w2.widget(), &made_of()) {
                return;
            }
            w2.toast(if ok { t("Settings saved") } else { t("Couldn't save the file") });
        });
    }));
    let w = win.clone();
    g.add(&action_row(t("Restore settings from a file"), Some(t("Shows what will be replaced first")), Some("docctrl-upload-symbolic"), move || {
        if !can(&w, t("Nothing was restored")) {
            return;
        }
        lock::expect_return();
        let d = gtk::FileDialog::builder().modal(true).build();
        let w2 = w.clone();
        d.open(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let Some(p) = file.path() else { return };
            let bytes = match std::fs::metadata(&p) {
                Ok(m) if m.len() as usize > backup::MAX_BYTES => {
                    w2.toast(t("This isn't a DocCtrl settings file"));
                    return;
                }
                Ok(_) => std::fs::read(&p).ok(),
                Err(_) => None,
            };
            let Some(bytes) = bytes else {
                w2.toast(t("Couldn't read the file"));
                return;
            };
            match backup::parse(&String::from_utf8_lossy(&bytes)) {
                Err(BackupError::TooNew) => w2.toast(t("This file is from a newer DocCtrl. Update the app first.")),
                Err(BackupError::NotValid) => w2.toast(t("This isn't a DocCtrl settings file")),
                Ok(b) => restore_question(&w2, b),
            }
        });
    }));
    col.append(&g);
}

fn restore_question(win: &Window, b: backup::Backup) {
    let when: String = b.created_at.clone().unwrap_or_else(|| "?".into()).chars().take(10).collect();
    let body = f("Saved on {date}.\n\nThis replaces your reading settings, library folders and appearance.\n\nPrivacy settings can only get stricter: the file can turn remembering recent documents off or make Lock again sooner, never the other way round. The app lock and your PIN don't change.", &[("date", &when)]);
    let w = win.clone();
    confirm(win.widget(), t("Restore these settings?"), &body, t("Restore"), false, move || {
        let s = settings::update(|s| *s = backup::apply(&b, s));
        crate::theme::apply(&s.theme);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
        events::emit(Event::Settings);
        w.toast(t("Settings restored"));
    });
}

fn privacy_group(win: &Window, col: &gtk::Box, s: &settings::Settings) {
    let footer = if crate::sandbox::network_blocked() {
        t("DocCtrl can't go online: the system cuts it off from every network while it runs, and scripts in documents never run. Links to websites open in your browser only after you say so.")
    } else {
        t("DocCtrl never goes online and never runs scripts in documents. (This phone doesn't let apps lock themselves out of the network, so that isn't enforced by the system.)")
    };
    let g = group(Some(t("Privacy and security")), Some(footer));
    let net = row(t("Network"), Some(if crate::sandbox::network_blocked() { t("Blocked by the system") } else { t("Not used") }), Some("network-offline-symbolic"));
    g.add(&net);
    g.add(&switch_row(t("Remember recent documents"), Some(t("With the page you were on, zoom and bookmarks. Off: DocCtrl keeps nothing about what you open.")), Some("document-open-recent-symbolic"), s.remember_recents, |on| {
        set(|s| s.remember_recents = on);
        if !on {
            recents::clear_all();
        }
        events::emit(Event::Recents);
    }));
    let w = win.clone();
    g.add(&action_row(t("Clear recent documents"), Some(t("Forgets the list, places, bookmarks and page pictures")), Some("user-trash-symbolic"), move || {
        let w2 = w.clone();
        confirm(w.widget(), t("Clear recent documents?"), t("DocCtrl forgets every document you opened, where you were in it and your bookmarks. The files themselves stay."), t("Clear"), true, move || {
            recents::clear_all();
            events::emit(Event::Recents);
            w2.toast(t("Recent documents cleared"));
        });
    }));
    let w = win.clone();
    let sw = switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening DocCtrl")), Some("system-lock-screen-symbolic"), lock::enabled(), move |on| {
        if on == lock::enabled() {
            return;
        }
        if on {
            crate::ui::lock::enable(&w);
        } else {
            crate::ui::lock::disable(&w);
        }
    });
    // Back on Settings without finishing the PIN page: the switch shows the real state.
    sw.connect_map(|r| r.set_active(lock::enabled()));
    g.add(&sw);
    if lock::enabled() {
        let w = win.clone();
        g.add(&nav_row(t("Change app PIN"), Some(&f("At least {n} digits, separate from your phone's PIN", &[("n", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || crate::ui::lock::change(&w)));
        let fp_on = lock::fingerprint_enabled();
        let fp = switch_row(t("Unlock with fingerprint"), Some(t("Your fingerprint, checked by the phone itself. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), fp_on, {
            let w = win.clone();
            move |on| {
                if on == lock::fingerprint_enabled() {
                    return;
                }
                if !on {
                    rt::spawn_local(async { rt::run(lock::disable_fingerprint()).await });
                    return;
                }
                let (w2, stays) = (w.clone(), crate::ui::lock::page_stays(&w));
                crate::ui::lock::before_fingerprint(&w, std::rc::Rc::new(move |at| {
                    if lock::locks() != at {
                        return;
                    }
                    // Confirm your fingerprint once before it can unlock.
                    let (w, stays) = (w2.clone(), stays.clone());
                    w.toast(t("Touch the fingerprint sensor"));
                    rt::spawn_local(async move {
                        let front = w.widget().clone();
                        let matched = fprint::ask(None, || lock::locks() == at && front.is_active() && stays()).await == fprint::Answer::Match;
                        let fingers = if matched { fprint::fingers().await } else { None };
                        let ok = lock::locks() == at && rt::run(lock::enable_fingerprint(fingers)).await;
                        if lock::locks() != at {
                            return;
                        }
                        if !ok {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        events::emit(Event::Settings);
                    });
                }));
            }
        });
        // Left without the PIN: the switch shows the real state again.
        fp.connect_map(|r| r.set_active(lock::fingerprint_enabled()));
        if !fp_on {
            let fp2 = fp.clone();
            fp.set_sensitive(false);
            rt::spawn_local(async move {
                let have = fprint::available().await;
                fp2.set_sensitive(have);
                if !have {
                    fp2.set_subtitle(t("Set up a fingerprint on this phone first"));
                }
            });
        }
        g.add(&fp);
        g.add(&choice(win, t("Lock again"), "alarm-symbolic", LOCK_TIMEOUTS.iter().map(|s| (*s, lock_timeout_label(*s).to_string())).collect(), s.lock_timeout, |v| set(|s| s.lock_timeout = v)));
    }
    col.append(&g);
}
