// SPDX-License-Identifier: GPL-3.0-only
//! DocCtrl's settings, in ~/.config/docctrl/settings.json.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::data::paths;

/// Seconds away before the app lock asks again; -1 = only when the app restarts.
pub const LOCK_TIMEOUTS: [i64; 6] = [0, 60, 300, 900, 3600, -1];
/// The names of [LOCK_TIMEOUTS] in the settings file (the same as the other Ctrl apps').
pub const LOCK_NAMES: [&str; 6] = ["IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1", "RESTART"];
/// How a document fits the screen when it's opened for the first time.
pub const FITS: [&str; 2] = ["width", "page"];
/// The page colours: as the document has them, dark (inverted, colours kept), sepia, or dark
/// only while the app is dark.
pub const COLOURS: [&str; 4] = ["normal", "night", "sepia", "auto"];
/// Scrolling: one long column of pages, or one page at a time (swipe sideways).
pub const SCROLLS: [&str; 2] = ["continuous", "single"];
/// E-book text sizes, in percent.
pub const TEXT_SIZES: [u32; 7] = [80, 90, 100, 115, 130, 150, 175];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub fit: String,
    pub colours: String,
    pub scroll: String,
    /// The screen stays on while a document is open.
    pub keep_screen_on: bool,
    /// Recent documents (with the page you were on, zoom and bookmarks) are remembered.
    pub remember_recents: bool,
    /// E-books: text size in percent, and a serif or sans-serif font.
    pub text_size: u32,
    pub serif: bool,
    /// Documents and Downloads are in the library.
    pub use_xdg_folders: bool,
    /// Folders added to the library.
    pub extra_folders: Vec<String>,
    pub lock_timeout: i64,
    /// System, Light, Dark or Black.
    pub theme: String,
    /// "Colour from wallpaper": the tones come from the phone's accent colour instead of slate.
    pub wallpaper_colour: bool,
    pub reduce_transparency: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fit: "width".into(),
            colours: "normal".into(),
            scroll: "continuous".into(),
            keep_screen_on: true,
            remember_recents: true,
            text_size: 100,
            serif: true,
            use_xdg_folders: true,
            extra_folders: vec![],
            lock_timeout: 0,
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
        }
    }
}

static CACHE: Mutex<Option<Settings>> = Mutex::new(None);
/// One change at a time: two threads would each save what the other hadn't changed yet.
static CHANGING: Mutex<()> = Mutex::new(());

pub fn path() -> std::path::PathBuf {
    paths::config_dir().join("settings.json")
}

pub fn clean(mut s: Settings) -> Settings {
    let d = Settings::default();
    if !FITS.contains(&s.fit.as_str()) {
        s.fit = d.fit;
    }
    if !COLOURS.contains(&s.colours.as_str()) {
        s.colours = d.colours;
    }
    if !SCROLLS.contains(&s.scroll.as_str()) {
        s.scroll = d.scroll;
    }
    if !TEXT_SIZES.contains(&s.text_size) {
        s.text_size = 100;
    }
    if !LOCK_TIMEOUTS.contains(&s.lock_timeout) {
        s.lock_timeout = 0;
    }
    if !crate::theme::CHOICES.iter().any(|(k, _)| *k == s.theme) {
        s.theme = d.theme;
    }
    let mut seen = std::collections::HashSet::new();
    s.extra_folders.retain(|x| !x.is_empty() && seen.insert(x.clone()));
    s
}

pub fn load() -> Settings {
    let mut c = CACHE.lock().unwrap();
    if let Some(s) = c.as_ref() {
        return s.clone();
    }
    let s: Settings = crate::intact::load(&path());
    let s = clean(s);
    *c = Some(s.clone());
    s
}

/// Saves a change; returns the settings after it. A failing disk drops the change from the file
/// but never closes the app.
pub fn update(f: impl FnOnce(&mut Settings)) -> Settings {
    let _one = CHANGING.lock();
    let mut s = load();
    f(&mut s);
    let s = clean(s);
    *CACHE.lock().unwrap() = Some(s.clone());
    // (Not written: that is said, saved.rs.)
    crate::saved::json(&s, |b| crate::intact::write(&path(), b));
    s
}

/// Back to the defaults ("Forgot PIN?"). False: the old ones are still there.
pub fn reset() -> bool {
    if !erase(&path()) {
        return false;
    }
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Settings::default());
    true
}

/// [file] and what was set aside of it are off the disk. False: something is still there.
fn erase(file: &std::path::Path) -> bool {
    let gone = std::fs::remove_file(file).is_ok() || file.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    gone && file.parent().is_none_or(crate::intact::forget)
}

pub fn lock_name(seconds: i64) -> &'static str {
    LOCK_TIMEOUTS.iter().position(|x| *x == seconds).map(|i| LOCK_NAMES[i]).unwrap_or("IMMEDIATELY")
}

pub fn lock_from_name(n: &str) -> Option<i64> {
    LOCK_NAMES.iter().position(|x| *x == n).map(|i| LOCK_TIMEOUTS[i])
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn settings_that_cannot_be_deleted_are_told() {
        // (Root may do everything: this thread becomes a user without rights.)
        if unsafe { libc::geteuid() } == 0 {
            unsafe { libc::syscall(libc::SYS_setfsuid, 65534) };
        }
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("reset-doc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("settings.json");
        std::fs::write(&f, "{}").unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(std::fs::write(d.join("x"), "x").is_err(), "the folder can be written, so this proves nothing");
        assert!(!erase(&f));
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(erase(&f) && !f.exists());
        // Nothing there is fine too.
        assert!(erase(&f));
        let _ = std::fs::remove_dir_all(&d);
    }
}
