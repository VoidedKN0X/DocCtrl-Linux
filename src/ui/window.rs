// SPDX-License-Identifier: GPL-3.0-only
//! The window: navigation, toasts, the app lock and the tabs.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::lock;

/// Something to open once DocCtrl is unlocked.
#[derive(Clone)]
pub enum Pending {
    Tab(&'static str),
    /// Files another app opened with DocCtrl (and the page to start on).
    Open(Vec<gio::File>, Option<usize>),
}

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    pending: RefCell<Vec<Pending>>,
    select_tab: RefCell<Option<Rc<dyn Fn(&str)>>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("DocCtrl").default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::cover::install(&win, &toasts);
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        win.connect_close_request(|_| {
            lock::left_app();
            // The open document saves where you were.
            crate::ui::reader::save_all();
            CURRENT.with(|c| c.replace(None));
            glib::Propagation::Proceed
        });
        // Esc goes back too while nothing on the page has the focus yet (a document just opened): it gets no keys then.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(|_, key, _, _| {
            let Some(me) = Window::current() else { return glib::Propagation::Proceed };
            if key == gtk::gdk::Key::Escape && gtk::prelude::GtkWindowExt::focus(&me.0.win).is_none() && !crate::ui::cover::shown(me.widget()) && me.0.nav.pop() {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        win.add_controller(keys);
        win.connect_is_active_notify(|w| {
            let Some(me) = Window::current() else { return };
            if !w.is_active() {
                lock::left_app();
                crate::ui::reader::save_all();
            } else {
                if lock::needs_unlock() {
                    me.show_lock();
                }
                crate::data::away::here();
            }
        });
        // Closed screens are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        crate::ui::touchtext::install(&win);
        let this = Self(Rc::new(Inner { win, nav, toasts, pending: RefCell::new(vec![]), select_tab: RefCell::new(None) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        // Locked before it's on the screen again, not once it is.
        if lock::enabled() && lock::needs_unlock() {
            self.show_lock();
        }
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        push_when_free(&self.0.nav, p.clone(), 0);
    }
    /// Messages sit above the floating tab bar while the tabs show, not on it.
    fn lift_toasts(&self) {
        if self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home") {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
    }
    pub fn toast(&self, t: &str) {
        // A long text wraps instead of being cut off at the edge of the message. A short one stays whole (the message would break its only word).
        let toast = adw::Toast::new("");
        // Fewer characters a line when the text is large, or the message is measured wider than the screen,
        // too low for its lines, and the first and last line are cut off.
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        let label = gtk::Label::builder().label(t).wrap(t.chars().count() as i32 > chars).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
        toast.set_custom_title(Some(&label));
        toast.set_timeout(4);
        self.lift_toasts();
        self.0.toasts.add_toast(toast);
    }
    /// A message with a button. The caller dismisses it when it no longer counts.
    pub fn toast_action(&self, text: &str, button: &str, on: impl Fn() + 'static) -> adw::Toast {
        let toast = adw::Toast::new("");
        toast.set_timeout(5);
        crate::ui::toast_button::set(&toast, text, button, on);
        self.lift_toasts();
        self.0.toasts.add_toast(toast.clone());
        toast
    }
    pub fn set_select_tab(&self, f: Rc<dyn Fn(&str)>) {
        self.0.select_tab.replace(Some(f));
    }
    pub fn select_tab(&self, name: &str) {
        if let Some(h) = self.0.nav.find_page("home") {
            self.0.nav.pop_to_page(&h);
        }
        let f = self.0.select_tab.borrow().clone();
        if let Some(f) = f {
            f(name);
        }
    }

    pub fn start(&self) {
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.0.win.is_visible() && !crate::ui::cover::shown(&me.0.win) && !crate::data::lock::needs_unlock();
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        if lock::needs_unlock() {
            lock::lock();
        }
        self.show_main();
        if lock::enabled() && lock::is_locked() {
            self.show_lock();
        }
        self.tell_unreadable_later();
        crate::saved::later();
    }

    /// Reads the recent documents off the window's thread (the keyring may take a moment), then says what
    /// couldn't be read, once.
    fn tell_unreadable_later(&self) {
        if lock::enabled() && lock::is_locked() {
            return;
        }
        let win = self.0.win.clone();
        crate::rt::spawn_local(async move {
            let _ = gtk::gio::spawn_blocking(crate::data::recents::list).await;
            tell_unreadable(&win);
        });
    }

    pub fn show_main(&self) {
        self.0.select_tab.replace(None);
        // Behind the lock nothing is read yet: a keyring that doesn't answer would hold up the lock screen.
        if lock::enabled() && lock::is_locked() {
            let blank = adw::NavigationPage::builder().title("DocCtrl").tag("blank").child(&gtk::Box::new(gtk::Orientation::Vertical, 0)).build();
            self.0.nav.replace(&[blank]);
            return;
        }
        // The screens it replaces are freed (release.rs), like closed ones.
        let old: Vec<gtk::Widget> = self.0.nav.navigation_stack().iter::<gtk::Widget>().flatten().collect();
        self.0.nav.replace(&[crate::ui::home::page(self)]);
        for p in old {
            crate::ui::release::removed(&p);
        }
        self.run_pending();
    }

    pub fn show_lock(&self) {
        if crate::ui::cover::shown(&self.0.win) {
            return;
        }
        lock::lock();
        // Nothing of the app shows while it's locked: open sheets and dialogs close, and the open
        // document goes (where you were is saved).
        let mut dialog = self.0.win.visible_dialog();
        while let Some(d) = dialog {
            d.force_close();
            dialog = self.0.win.visible_dialog();
        }
        if self.0.win.is_fullscreen() {
            self.0.win.unfullscreen();
        }
        if let Some(h) = self.0.nav.find_page("home") {
            self.0.nav.pop_to_page(&h);
        }
        crate::ui::lock::lock_screen(self);
    }

    /// After unlocking.
    pub fn unlocked(&self) {
        if self.0.nav.find_page("blank").is_some() {
            self.show_main();
        }
        self.tell_unreadable_later();
        self.run_pending();
        crate::saved::later();
    }

    /// Waits for [start].
    pub fn queue(&self, p: Pending) {
        self.0.pending.borrow_mut().push(p);
    }

    pub fn open(&self, p: Pending) {
        self.0.pending.borrow_mut().push(p);
        self.run_pending();
    }

    fn run_pending(&self) {
        if lock::enabled() && lock::is_locked() {
            return;
        }
        let list = std::mem::take(&mut *self.0.pending.borrow_mut());
        for p in list {
            match p {
                Pending::Tab(t) => self.select_tab(t),
                Pending::Open(files, page) => {
                    for f in files {
                        crate::ui::reader::open_file(self, &f, page);
                    }
                }
            }
        }
    }
}

/// Pushes `p`, or, while a page with its tag is still leaving (the screen was closed and opened again
/// during the back transition), once that one has gone. AdwNavigationView refuses a second page with
/// the same tag: the screen didn't open.
fn push_when_free(nav: &adw::NavigationView, p: adw::NavigationPage, tries: u32) {
    let old = p.tag().and_then(|t| nav.find_page(&t));
    match old {
        None => nav.push(&p),
        Some(old) if old == p => {}
        Some(old) => {
            let in_stack = (0..nav.navigation_stack().n_items()).any(|i| nav.navigation_stack().item(i).as_ref() == Some(old.upcast_ref()));
            if in_stack || tries >= 20 {
                // Still open (or never leaving): this one without the tag.
                p.set_tag(None);
                nav.push(&p);
            } else {
                let nav = nav.clone();
                gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || push_when_free(&nav, p, tries + 1));
            }
        }
    }
}

/// Says once what of the app's own files couldn't be read.
pub fn tell_unreadable(win: &impl IsA<gtk::Widget>) {
    // Behind the app lock the note stays where it is: unlocking calls this again.
    if win.as_ref().downcast_ref::<adw::ApplicationWindow>().is_some_and(crate::ui::cover::shown) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::recents::path(), crate::i18n::t("Recent documents, your places and bookmarks: some may be missing.")),
        (crate::data::settings::path(), crate::i18n::t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::lock::lost_file(), crate::i18n::t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again.")),
    ]);
}
