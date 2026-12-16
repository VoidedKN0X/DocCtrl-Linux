// SPDX-License-Identifier: GPL-3.0-only
//! Encryption at rest, as in the Android app (SealedFile.kt): the recent documents (with your
//! places and bookmarks) and their first-page pictures are sealed with AES-256-GCM under the app's
//! data key, 32 random bytes kept in the keyring:
//!
//!     "DOCCTRL-REST1" | IV (12) | ciphertext + tag (16)
//!
//! - A file that doesn't start with that marker is an ordinary file from before (or from a time
//!   without a keyring): it still reads, and is sealed in place as soon as the keyring answers.
//! - Without a keyring, files are written as before (private to you, mode 0600), like the other
//!   Ctrl apps do.
//! - A sealed file is never written over while it can't be opened: when the keyring can't be
//!   reached, [read] says [Read::Locked] and the caller writes nothing; when the keyring answers
//!   but its key doesn't open the file (the key is gone, or the file is damaged), the file is moved
//!   aside as `<name>.unreadable` and a new one starts.
//! - Every write goes through a temporary file, a sync and a rename.

use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use rand::RngCore;

pub const MAGIC: &[u8] = b"DOCCTRL-REST1";
const IV: usize = 12;
const TAG: usize = 16;

/// What [read] found.
#[derive(Debug, PartialEq)]
pub enum Read {
    /// No file (or one that couldn't be opened, now moved aside).
    Missing,
    Data(Vec<u8>),
    /// Sealed, and the keyring can't be reached right now: nothing may be written in its place.
    Locked,
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; IV];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = MAGIC.to_vec();
    out.extend(iv);
    out.extend(cipher.encrypt(&aes_gcm::Nonce::from(iv), Payload { msg: plain, aad: MAGIC }).expect("encrypt"));
    out
}

/// None for a wrong key or a damaged file.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let body = sealed.strip_prefix(MAGIC)?;
    if body.len() < IV + TAG {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(&aes_gcm::Nonce::from(<[u8; IV]>::try_from(&body[..IV]).ok()?), Payload { msg: &body[IV..], aad: MAGIC }).ok()
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    path.with_file_name(format!("{}{suffix}", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")))
}

/// Replaces [path] in one step with [bytes], readable only by you.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    if let Some(d) = path.parent() {
        if !d.exists() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
        }
    }
    let tmp = sibling(path, ".tmp");
    let r = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        // A leftover from an older version keeps its mode on open: make it private too.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Reads [path]. An ordinary file is sealed in place when the keyring answers (the move from
/// earlier versions); see the rules at the top for a sealed file that can't be opened.
pub fn read(path: &Path) -> Read {
    let Ok(bytes) = std::fs::read(path) else { return Read::Missing };
    if !is_sealed(&bytes) {
        if !bytes.is_empty() {
            if let Some(k) = key() {
                let sealed = seal(&k, &bytes);
                // Only a copy that opens again takes the ordinary file's place.
                if open(&k, &sealed).as_deref() == Some(&bytes[..]) {
                    let _ = write_atomic(path, &sealed);
                }
            }
        }
        return Read::Data(bytes);
    }
    // A key means the keyring was reached: a file it can't open is lost (the key was replaced, or
    // the file is damaged).
    let Some(k) = key() else { return Read::Locked };
    match open(&k, &bytes) {
        Some(plain) => Read::Data(plain),
        None => {
            let mut aside = sibling(path, ".unreadable");
            if aside.exists() {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                aside = sibling(path, &format!(".unreadable.{now}"));
            }
            if std::fs::rename(path, &aside).is_ok() { Read::Missing } else { Read::Locked }
        }
    }
}

/// Replaces [path] with [plain], sealed (as it is without a keyring). Callers don't call this after
/// [Read::Locked].
pub fn write(path: &Path, plain: &[u8]) -> std::io::Result<()> {
    match key() {
        Some(k) => write_atomic(path, &seal(&k, plain)),
        None => write_atomic(path, plain),
    }
}

/// Removes [path] and what was set aside next to it (Clear, Forgot PIN).
pub fn delete(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(sibling(path, ".tmp"));
    let Some(name) = path.file_name().and_then(|n| n.to_str()).map(|n| format!("{n}.unreadable")) else { return };
    for e in path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---------- The data key ----------

#[cfg(test)]
thread_local! {
    /// The data key of the test that runs on this thread (None: no keyring). Unit tests never
    /// touch a real keyring.
    pub static TEST_KEY: std::cell::Cell<Option<[u8; 32]>> = const { std::cell::Cell::new(Some([7u8; 32])) };
}

#[cfg(test)]
fn key() -> Option<[u8; 32]> {
    TEST_KEY.with(|k| k.get())
}

/// The data key, made the first time it's needed. None when the keyring can't be reached; that
/// isn't asked again for half a minute, so a keyring that doesn't answer can't stall every read.
#[cfg(not(test))]
fn key() -> Option<[u8; 32]> {
    use std::time::{Duration, Instant};
    static STATE: std::sync::Mutex<(Option<[u8; 32]>, Option<Instant>)> = std::sync::Mutex::new((None, None));
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if s.0.is_some() {
        return s.0;
    }
    if s.1.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
        return None;
    }
    s.0 = fetch_key();
    s.1 = s.0.is_none().then(Instant::now);
    s.0
}

/// From the keyring, made (and stored) when there is none yet. Never a new key in place of one
/// that exists but can't be read right now.
#[cfg(not(test))]
fn fetch_key() -> Option<[u8; 32]> {
    use std::collections::HashMap;
    let kind = if crate::test_mode() { "data-key-test" } else { "data-key" };
    let app = crate::app_id().to_string();
    let find = async move {
        let attrs = HashMap::from([("application", app.as_str()), ("kind", kind)]);
        let kr = oo7::Keyring::new().await.ok()?;
        let _ = kr.unlock().await;
        let items = kr.search_items(&attrs).await.ok()?;
        if let Some(item) = items.first() {
            return <[u8; 32]>::try_from(&item.secret().await.ok()?[..]).ok();
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        kr.create_item("DocCtrl data key", &attrs, k.to_vec(), false).await.ok()?;
        // Only used once it's safely in the keyring.
        let back = kr.search_items(&attrs).await.ok()?;
        (<[u8; 32]>::try_from(&back.first()?.secret().await.ok()?[..]).ok()? == k).then_some(k)
    };
    // On a thread and runtime of its own (callable from anywhere); a keyring that never answers,
    // or an unlock prompt nobody sees, gives up after 15 s.
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        rt.block_on(async { tokio::time::timeout(std::time::Duration::from_secs(15), find).await.ok().flatten() })
    })
    .join()
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("docctrl-sealed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip() {
        let d = dir("rt");
        let p = d.join("a.json");
        assert_eq!(read(&p), Read::Missing);
        write(&p, b"[\"private\"]").unwrap();
        let disk = std::fs::read(&p).unwrap();
        assert!(is_sealed(&disk));
        assert!(!disk.windows(7).any(|w| w == b"private"));
        assert_eq!(read(&p), Read::Data(b"[\"private\"]".to_vec()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!sibling(&p, ".tmp").exists());
        // Never the same bytes twice (a new IV every time), and a changed byte doesn't open.
        assert_ne!(seal(&[1; 32], b"x"), seal(&[1; 32], b"x"));
        let mut bad = seal(&[1; 32], b"hello");
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert_eq!(open(&[1; 32], &bad), None);
        assert_eq!(open(&[2; 32], &seal(&[1; 32], b"hello")), None);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ordinary_file_is_sealed_in_place() {
        let d = dir("mig");
        let p = d.join("a.json");
        std::fs::write(&p, b"{\"old\":true}").unwrap();
        // Without a keyring it reads and stays as it is.
        TEST_KEY.with(|k| k.set(None));
        assert_eq!(read(&p), Read::Data(b"{\"old\":true}".to_vec()));
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"old\":true}");
        // And is written as before.
        write(&p, b"{\"old\":false}").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"old\":false}");
        // With one, reading it seals it.
        TEST_KEY.with(|k| k.set(Some([7; 32])));
        assert_eq!(read(&p), Read::Data(b"{\"old\":false}".to_vec()));
        assert!(is_sealed(&std::fs::read(&p).unwrap()));
        assert_eq!(read(&p), Read::Data(b"{\"old\":false}".to_vec()));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn unreadable_is_never_written_over() {
        let d = dir("lock");
        let p = d.join("a.json");
        write(&p, b"kept").unwrap();
        let sealed = std::fs::read(&p).unwrap();
        // The keyring can't be reached: locked, and the file stays.
        TEST_KEY.with(|k| k.set(None));
        assert_eq!(read(&p), Read::Locked);
        assert_eq!(std::fs::read(&p).unwrap(), sealed);
        // The keyring answers with another key: set aside, a new file starts.
        TEST_KEY.with(|k| k.set(Some([8; 32])));
        assert_eq!(read(&p), Read::Missing);
        assert!(!p.exists());
        assert_eq!(std::fs::read(sibling(&p, ".unreadable")).unwrap(), sealed);
        write(&p, b"new").unwrap();
        assert_eq!(read(&p), Read::Data(b"new".to_vec()));
        delete(&p);
        assert!(std::fs::read_dir(&d).unwrap().next().is_none());
        std::fs::remove_dir_all(&d).ok();
    }
}
