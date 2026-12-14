// SPDX-License-Identifier: GPL-3.0-only
//! A DocCtrl settings file: only switches and choices, never the PIN, keys, recent documents or
//! bookmarks. Every field is optional, so a file from an older or newer version restores what it
//! can. Privacy settings only get stricter.

use serde::{Deserialize, Serialize};

use crate::data::settings::{self, Settings, LOCK_TIMEOUTS};

pub const FORMAT: &str = "docctrl-settings";
pub const VERSION: i32 = 1;
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colours: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_screen_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remember_recents: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serif: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_xdg_folders: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_folders: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_timeout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper_colour: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduce_transparency: Option<bool>,
}

impl Default for Backup {
    fn default() -> Self {
        Backup {
            format: FORMAT.into(),
            version: VERSION,
            app_version: None,
            created_at: None,
            fit: None,
            colours: None,
            scroll: None,
            keep_screen_on: None,
            remember_recents: None,
            text_size: None,
            serif: None,
            use_xdg_folders: None,
            extra_folders: None,
            lock_timeout: None,
            theme: None,
            wallpaper_colour: None,
            reduce_transparency: None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum BackupError {
    NotValid,
    TooNew,
}

pub fn export(s: &Settings, now: &str) -> String {
    let b = Backup {
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        created_at: Some(now.into()),
        fit: Some(s.fit.clone()),
        colours: Some(s.colours.clone()),
        scroll: Some(s.scroll.clone()),
        keep_screen_on: Some(s.keep_screen_on),
        remember_recents: Some(s.remember_recents),
        text_size: Some(s.text_size),
        serif: Some(s.serif),
        use_xdg_folders: Some(s.use_xdg_folders),
        extra_folders: Some(s.extra_folders.clone()),
        lock_timeout: Some(settings::lock_name(s.lock_timeout).into()),
        theme: Some(s.theme.clone()),
        wallpaper_colour: Some(s.wallpaper_colour),
        reduce_transparency: Some(s.reduce_transparency),
        ..Backup::default()
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Backup, BackupError> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        return Err(BackupError::NotValid);
    }
    let b: Backup = serde_json::from_value(v).map_err(|_| BackupError::NotValid)?;
    if b.version > VERSION {
        return Err(BackupError::TooNew);
    }
    Ok(b)
}

/// Whether [a] asks again at least as soon as [b] ("only after a restart" is the longest).
fn stricter(a: i64, b: i64) -> bool {
    let rank = |x: i64| LOCK_TIMEOUTS.iter().position(|y| *y == x).unwrap_or(0);
    rank(a) <= rank(b)
}

/// [b] restored over [cur]: reading and look settings are replaced; privacy only gets stricter
/// (the file can turn remembering recent documents off, never on, and make "Lock again" sooner).
pub fn apply(b: &Backup, cur: &Settings) -> Settings {
    let mut s = cur.clone();
    if let Some(v) = &b.fit {
        s.fit = v.clone();
    }
    if let Some(v) = &b.colours {
        s.colours = v.clone();
    }
    if let Some(v) = &b.scroll {
        s.scroll = v.clone();
    }
    if let Some(v) = b.keep_screen_on {
        s.keep_screen_on = v;
    }
    s.remember_recents = cur.remember_recents && b.remember_recents != Some(false);
    if let Some(v) = b.text_size {
        s.text_size = v;
    }
    if let Some(v) = b.serif {
        s.serif = v;
    }
    if let Some(v) = b.use_xdg_folders {
        s.use_xdg_folders = v;
    }
    if let Some(v) = &b.extra_folders {
        s.extra_folders = v.clone();
    }
    if let Some(t) = b.lock_timeout.as_deref().and_then(settings::lock_from_name) {
        if stricter(t, cur.lock_timeout) {
            s.lock_timeout = t;
        }
    }
    if let Some(v) = &b.theme {
        s.theme = v.clone();
    }
    if let Some(v) = b.wallpaper_colour {
        s.wallpaper_colour = v;
    }
    if let Some(v) = b.reduce_transparency {
        s.reduce_transparency = v;
    }
    settings::clean(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_stricter_only() {
        let mut s = Settings::default();
        s.fit = "page".into();
        s.colours = "sepia".into();
        s.text_size = 130;
        s.lock_timeout = 300;
        s.extra_folders = vec!["/tmp/books".into()];
        let b = parse(&export(&s, "2026-01-02T10:00:00+01:00")).unwrap();
        let mut cur = Settings::default();
        cur.lock_timeout = 60;
        cur.remember_recents = false;
        let back = apply(&b, &cur);
        assert_eq!(back.fit, "page");
        assert_eq!(back.colours, "sepia");
        assert_eq!(back.text_size, 130);
        assert_eq!(back.extra_folders, vec!["/tmp/books".to_string()]);
        // A file never makes "Lock again" wait longer, never turns recents back on.
        assert_eq!(back.lock_timeout, 60);
        assert!(!back.remember_recents);
    }

    #[test]
    fn rejects_other_files() {
        assert_eq!(parse("{}"), Err(BackupError::NotValid));
        assert_eq!(parse(r#"{"format":"docctrl-settings","version":9}"#), Err(BackupError::TooNew));
        let s = apply(&parse(r#"{"format":"docctrl-settings","version":1,"fit":"nonsense","textSize":3}"#).unwrap(), &Settings::default());
        assert_eq!(s.fit, "width");
        assert_eq!(s.text_size, 100);
    }
}
