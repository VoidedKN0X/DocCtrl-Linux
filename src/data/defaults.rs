// SPDX-License-Identifier: GPL-3.0-only
//! DocCtrl as the phone's document viewer: the same defaults GNOME Settings' Default Apps reads
//! and sets (the user's mimeapps.list). Choosing it for PDFs sets application/pdf; for e-books and
//! comics it sets EPUB and every comic book archive type.

use gtk::gio;
use gtk::prelude::*;

pub const PDF_TYPES: [&str; 2] = ["application/pdf", "application/x-pdf"];
pub const BOOK_TYPES: [&str; 6] = ["application/epub+zip", "application/vnd.comicbook+zip", "application/x-cbz", "application/vnd.comicbook-rar", "application/x-cbr", "application/x-cb7"];

fn me() -> Option<gio::AppInfo> {
    let id = format!("{}.desktop", crate::APP_ID);
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id))
}

/// Whether DocCtrl opens PDFs (or e-books and comics) by default now.
pub fn is_default(books: bool) -> bool {
    let id = format!("{}.desktop", crate::APP_ID);
    let ty = if books { "application/epub+zip" } else { "application/pdf" };
    gio::AppInfo::default_for_type(ty, false).and_then(|a| a.id()).is_some_and(|x| x == id)
}

/// Makes DocCtrl the default for PDFs (or e-books and comics). False when its desktop entry isn't
/// installed.
pub fn make_default(books: bool) -> bool {
    let Some(app) = me() else { return false };
    let types: &[&str] = if books { &BOOK_TYPES } else { &PDF_TYPES };
    types.iter().fold(true, |ok, t| app.set_as_default_for_type(t).is_ok() && ok)
}

/// Other apps that open [content_type] ("Open with"), DocCtrl itself left out.
pub fn others_for(content_type: &str) -> Vec<gio::AppInfo> {
    let me = format!("{}.desktop", crate::APP_ID);
    gio::AppInfo::all_for_type(content_type).into_iter().filter(|a| a.id().is_none_or(|x| x != me && !x.starts_with("com.vknxworks.DocCtrl"))).filter(|a| a.should_show()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the desktop entry in a test data folder, DocCtrl becomes the default in a test config
    /// folder (DOCCTRL_TEST_MIME=1 runs, which keep their environment to themselves).
    #[test]
    fn becomes_default() {
        if std::env::var("DOCCTRL_TEST_MIME").is_err() {
            return;
        }
        let d = std::env::temp_dir().join(format!("docctrl-mime-{}", std::process::id()));
        let apps = d.join("data/applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(d.join("config")).unwrap();
        let entry = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/data/com.vknxworks.DocCtrl.desktop")).unwrap().replace("Exec=docctrl", "Exec=/bin/true");
        std::fs::write(apps.join("com.vknxworks.DocCtrl.desktop"), entry).unwrap();
        unsafe {
            std::env::set_var("XDG_DATA_HOME", d.join("data"));
            std::env::set_var("XDG_CONFIG_HOME", d.join("config"));
        }
        assert!(!is_default(false));
        assert!(make_default(false));
        assert!(is_default(false));
        assert!(make_default(true));
        assert!(is_default(true));
        let list = std::fs::read_to_string(d.join("config/mimeapps.list")).unwrap();
        assert!(list.contains("application/pdf=com.vknxworks.DocCtrl.desktop"));
        std::fs::remove_dir_all(&d).ok();
    }
}
