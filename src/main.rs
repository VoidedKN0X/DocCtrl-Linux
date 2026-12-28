// SPDX-License-Identifier: GPL-3.0-only
//! DocCtrl for Linux phones: a private, offline viewer for PDFs, e-books (EPUB), comic books
//! (CBZ, CBR, CB7, CBT) and images, on GTK4/libadwaita. It never goes online: the kernel cuts it
//! off from every network (see sandbox.rs), and JavaScript in PDFs is never run.


/// `debug!("…", …)`: a line on stderr with DOCCTRL_DEBUG=1, in test builds only (nothing otherwise).
#[cfg(feature = "testhooks")]
macro_rules! debug {
    ($($t:tt)*) => {
        crate::debug(&format!($($t)*))
    };
}
#[cfg(not(feature = "testhooks"))]
macro_rules! debug {
    ($($t:tt)*) => {{
        if false {
            let _ = format!($($t)*);
        }
    }};
}
/// Test and measuring hooks (environment variables) exist only in builds with the `testhooks`
/// feature; in a normal build they read as unset and their names aren't in the program.
#[cfg(feature = "testhooks")]
macro_rules! hook {
    ($n:expr) => {
        std::env::var($n)
    };
}
#[cfg(not(feature = "testhooks"))]
macro_rules! hook {
    ($n:expr) => {{
        let _ = &$n;
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
    }};
}
#[cfg(feature = "testhooks")]
#[allow(unused_macros)]
macro_rules! hook_os {
    ($n:expr) => {
        std::env::var_os($n)
    };
}
#[cfg(not(feature = "testhooks"))]
#[allow(unused_macros)]
macro_rules! hook_os {
    ($n:expr) => {{
        let _ = &$n;
        None::<std::ffi::OsString>
    }};
}

mod app;
mod data;
mod doc;
mod events;
mod haptic;
mod i18n;
// (Shared by the Ctrl apps: not every app uses all of it.)
#[allow(dead_code)]
mod intact;
mod picsize;
mod rt;
mod saved;
mod sandbox;
mod theme;
mod ui;


use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "com.vknxworks.DocCtrl";

/// The app id; test runs (DOCCTRL_TEST=1) have their own, so they never talk to the real one.
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.DocCtrl.Test" } else { APP_ID }
}

pub fn test_mode() -> bool {
    if !cfg!(feature = "testhooks") {
        return false;
    }
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| hook!("DOCCTRL_TEST").map(|v| !v.is_empty() && v != "0").unwrap_or(false))
}

/// Debug output with DOCCTRL_DEBUG=1 (only in builds with the `testhooks` feature).
#[cfg(feature = "testhooks")]
pub fn debug(msg: &str) {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *D.get_or_init(|| hook_os!("DOCCTRL_DEBUG").is_some()) {
        eprintln!("docctrl: {msg}");
    }
}

const HELP: &str = "Usage: docctrl [FILE...] [--library] [--page N]

  FILE...          open a document: PDF, EPUB, CBZ/CBR/CB7/CBT comic book or an image
  --page N         with FILE: open it on page N
  --library        open the Library tab
  --recent         open the Recent tab
";

fn main() -> glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    // First, while there is only this one thread: no network from here on.
    sandbox::enter();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?" that was cut off is finished before anything shows.
    if data::reset::pending() {
        rt::rt().block_on(data::reset::run());
    }
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("docctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: DocCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() {
                match ui::window::Window::current() {
                    Some(w) => w.show_lock(),
                    None => data::lock::lock(),
                }
            }
        });
        app::set(app);
        events::init();
        data::paths::clear_open_dir();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/DocCtrl/icons");
        }
        let s = data::settings::load();
        // Test hook: DOCCTRL_TEST_FONT / CTRL_FONT_SCALE=1.25 scales every text like the phone's text size setting.
        #[cfg(feature = "testhooks")]
        ui::soak::font("DOCCTRL_TEST_FONT");
        theme::init("/com/vknxworks/DocCtrl", &s.theme, s.wallpaper_colour, s.reduce_transparency);
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(|_, _| {
            if let Some(a) = app::get() {
                a.quit();
            }
        });
        app.add_action(&quit);
        app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
    });
    app.connect_open(|app, files, _| {
        activate(app, vec![ui::window::Pending::Open(files.to_vec(), None)]);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().skip(1).map(|a| a.to_string_lossy().to_string()).collect();
        let mut pending = vec![];
        let mut files: Vec<gio::File> = vec![];
        let mut page: Option<usize> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--help" | "-h" => {
                    cl.print_literal(HELP);
                    return glib::ExitCode::SUCCESS;
                }
                "--library" => pending.push(ui::window::Pending::Tab("library")),
                "--recent" => pending.push(ui::window::Pending::Tab("recent")),
                "--page" => {
                    page = args.get(i + 1).and_then(|p| p.parse::<usize>().ok()).map(|p| p.max(1) - 1);
                    i += 1;
                }
                a if a.starts_with("--") => {}
                a => files.push(cl.create_file_for_arg(a)),
            }
            i += 1;
        }
        if !files.is_empty() {
            pending.push(ui::window::Pending::Open(files, page));
        }
        activate(app, pending);
        glib::ExitCode::SUCCESS
    });
    let args: Vec<String> = std::env::args().collect();
    let code = app.run_with_args(&args);
    // Straight out: worker threads may still be letting go of documents, and the C libraries'
    // own clean-up at exit must not run at the same time.
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe { libc::_exit(code.get() as i32) }
}

pub fn activate(app: &adw::Application, pending: Vec<ui::window::Pending>) {
    let w = match ui::window::Window::current() {
        Some(w) => w,
        None => {
            let w = ui::window::Window::new(app);
            for p in pending {
                w.queue(p);
            }
            w.start();
            w.present();
            return;
        }
    };
    w.present();
    for p in pending {
        w.open(p);
    }
}
