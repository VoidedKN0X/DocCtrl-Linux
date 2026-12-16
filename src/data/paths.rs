// SPDX-License-Identifier: GPL-3.0-only
//! Where DocCtrl keeps things: the recent documents (with their places and bookmarks) and the app
//! lock's state in ~/.local/share/docctrl (readable only by you), settings in ~/.config/docctrl,
//! and first-page thumbnails in ~/.cache/docctrl. DOCCTRL_DATA points all of them elsewhere (tests
//! and checks on a device).

use std::path::{Path, PathBuf};

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700));
    p
}

/// Private app storage.
pub fn files_dir() -> PathBuf {
    if let Ok(d) = hook!("DOCCTRL_DATA") {
        return ensure(PathBuf::from(d));
    }
    ensure(gtk::glib::user_data_dir().join("docctrl"))
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = hook!("DOCCTRL_DATA") {
        return ensure(PathBuf::from(d).join("config"));
    }
    ensure(gtk::glib::user_config_dir().join("docctrl"))
}

pub fn thumbs_dir() -> PathBuf {
    if let Ok(d) = hook!("DOCCTRL_DATA") {
        return ensure(PathBuf::from(d).join("thumbs"));
    }
    ensure(gtk::glib::user_cache_dir().join("docctrl").join("thumbs"))
}

/// Copies of documents that came from another app or a network place, kept only while they're
/// open (ui/reader.rs).
pub fn open_dir() -> PathBuf {
    thumbs_dir().with_file_name("open")
}

/// Removes copies an earlier run left behind (it was killed, or the phone switched off): called
/// once at startup, when nothing is open yet.
pub fn clear_open_dir() {
    for e in std::fs::read_dir(open_dir()).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(e.path());
    }
}

/// Writes through a temporary file, a sync and a rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!("{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    {
        // Only for you (the recents, places and history say what you read and watch).
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
