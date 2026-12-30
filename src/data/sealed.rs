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
//!   but its key doesn't open the file (the key is gone, or the file is damaged), a copy of it is
//!   kept first and a new one starts (intact.rs).
//! - Every write goes through a temporary file, a sync and a rename.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use rand::RngCore;

pub const MAGIC: &[u8] = b"DOCCTRL-REST1";
const IV: usize = 12;
const TAG: usize = 16;

/// What [read] found.
#[derive(Debug, PartialEq)]
pub enum Read {
    /// No file (or one that can't be decrypted: a copy of it is kept).
    Missing,
    Data(Vec<u8>),
    /// There, but the file or the keyring can't be read right now: nothing may be written in its place.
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

/// Reads [path]. An ordinary file is sealed in place when the keyring answers (the move from
/// earlier versions); see the rules at the top for a sealed file that can't be opened.
pub fn read(path: &Path) -> Read {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
        Err(_) => return Read::Locked,
    };
    if !is_sealed(&bytes) {
        if let Some(k) = key() {
            seal_in_place(path, &k);
        }
        return Read::Data(bytes);
    }
    // A key means the keyring was reached: a file it can't open is lost (the key was replaced, or
    // the file is damaged).
    let Some(k) = key() else { return Read::Locked };
    match open(&k, &bytes) {
        Some(plain) => Read::Data(plain),
        None => {
            if crate::intact::damaged(path) == crate::intact::State::Damaged { Read::Missing } else { Read::Locked }
        }
    }
}

/// One write at a time: sealing a file afterwards never puts an older one back.
static WRITING: Mutex<()> = Mutex::new(());

/// The ordinary file [path] becomes a sealed one. False: it is still an ordinary one.
fn seal_in_place(path: &Path, key: &[u8; 32]) -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    if is_sealed(&bytes) || bytes.is_empty() {
        return true;
    }
    let sealed = seal(key, &bytes);
    // Only a copy that opens again takes the ordinary file's place.
    open(key, &sealed).as_deref() == Some(&bytes[..]) && crate::intact::write(path, &sealed).is_ok()
}

/// Replaces [path] with [plain], sealed. While the keyring is silent it is written as it is (only you can read it),
/// and sealed as soon as the keyring answers. Callers don't call this after [Read::Locked].
pub fn write(path: &Path, plain: &[u8]) -> std::io::Result<()> {
    let key = key();
    {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        match &key {
            Some(k) => crate::intact::write(path, &seal(k, plain))?,
            None => crate::intact::write(path, plain)?,
        }
    }
    if key.is_none() {
        seal_later(path);
    }
    Ok(())
}

/// Asks the keyring again while files wait to be sealed: after half a minute, then less often, up to every five
/// minutes. (One still waiting when the app closes is sealed the next time it's read.)
fn seal_later(path: &Path) {
    static WAITING: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
    let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if w.iter().any(|p| p == path) {
        return;
    }
    w.push(path.to_path_buf());
    if w.len() > 1 || cfg!(test) {
        return;
    }
    std::thread::spawn(|| {
        let mut pause = 31;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(pause));
            pause = (pause * 2).min(300);
            let Some(k) = key() else { continue };
            let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
            w.retain(|p| !seal_in_place(p, &k));
            if w.is_empty() {
                return;
            }
        }
    });
}

/// A small picture made from the document. One that doesn't open is simply made again.
pub fn read_picture(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if is_sealed(&bytes) {
        return open(&key()?, &bytes);
    }
    match read(path) {
        Read::Data(b) => Some(b),
        _ => None,
    }
}

/// [path] is empty now. (With a kept copy next to it, the empty list is written down.)
pub fn remove(path: &Path) {
    if crate::intact::complete(path) {
        let _ = std::fs::remove_file(path);
    } else {
        let _ = write(path, b"[]");
    }
}

/// Removes [path] and the copies kept of it (Clear, Forgot PIN).
pub fn delete(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(sibling(path, ".tmp"));
    let Some(name) = path.file_name().and_then(|n| n.to_str()).map(|n| format!("{n}.unreadable")) else { return };
    for e in path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if let Some(d) = path.parent() {
        crate::intact::forget(d);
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

/// Nobody waits longer than this for the keyring (it may be asking for its password).
#[cfg(not(test))]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(not(test))]
struct Asked {
    key: Option<[u8; 32]>,
    /// The keyring is being asked since then.
    since: Option<std::time::Instant>,
    /// It didn't answer then.
    refused: Option<std::time::Instant>,
}

#[cfg(not(test))]
static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Asked { key: None, since: None, refused: None });
#[cfg(not(test))]
static ANSWERED: std::sync::Condvar = std::sync::Condvar::new();

/// The data key, made the first time it's needed. None when the keyring can't be reached (that isn't asked
/// again for half a minute), or is still busy after [PATIENCE]: when the key does come, the recent documents open.
#[cfg(not(test))]
fn key() -> Option<[u8; 32]> {
    let mut s = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if s.key.is_none() && s.since.is_none() && s.refused.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30)) {
        s.since = Some(std::time::Instant::now());
        std::thread::spawn(|| {
            let k = fetch_key();
            let mut s = ASKED.lock().unwrap_or_else(|e| e.into_inner());
            (s.key, s.since, s.refused) = (k, None, k.is_none().then(std::time::Instant::now));
            drop(s);
            ANSWERED.notify_all();
            if k.is_some() {
                gtk::glib::MainContext::default().invoke(super::recents::opened);
            } else {
                keep_asking();
            }
        });
    }
    loop {
        if s.key.is_some() {
            return s.key;
        }
        let left = PATIENCE.checked_sub(s.since?.elapsed())?;
        s = ANSWERED.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// "Try again": the keyring may show the question for its password once more, also after a "no". What it opens then
/// comes back by itself.
pub fn try_now() {
    #[cfg(not(test))]
    std::thread::spawn(|| {
        super::guard::ask_again();
        ASKED.lock().unwrap_or_else(|e| e.into_inner()).refused = None;
        key();
    });
}

/// Asks a keyring that didn't answer again: after half a minute, then less often, up to every five minutes.
#[cfg(not(test))]
fn keep_asking() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let mut pause = 31;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(pause));
            if key().is_some() {
                break;
            }
            pause = (pause * 2).min(300);
        }
        ON.store(false, Ordering::SeqCst);
    });
}

/// The keyring hasn't given the data key (so far as it was asked).
pub fn silent() -> bool {
    #[cfg(test)]
    return key().is_none();
    #[cfg(not(test))]
    return ASKED.lock().unwrap_or_else(|e| e.into_inner()).key.is_none();
}

/// From the keyring, made (and stored) when there is none yet. Never a new key in place of one
/// that exists but can't be read right now.
#[cfg(not(test))]
fn fetch_key() -> Option<[u8; 32]> {
    use super::guard::{keyring, Secret};
    let kind = if crate::test_mode() { "data-key-test" } else { "data-key" };
    let app = crate::app_id().to_string();
    let find = async move {
        // Through the series' one keyring function. A keyring that didn't answer (`?` on the Err)
        // is never taken for "no key yet".
        if let Some(s) = keyring(&app, kind, Secret::GetKey).await.ok()? {
            return <[u8; 32]>::try_from(&s[..]).ok();
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        keyring(&app, kind, Secret::PutNew { label: "DocCtrl data key".to_string(), value: k.to_vec() }).await.ok()?;
        // Only used once it's safely in the keyring.
        let back = keyring(&app, kind, Secret::GetKey).await.ok()??;
        (<[u8; 32]>::try_from(&back[..]).ok()? == k).then_some(k)
    };
    // On a thread and runtime of its own (callable from anywhere). No limit over all of it: every step has its own in
    // guard.rs, and the question about the keyring's password stays up for two minutes, so there is time to type it.
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        rt.block_on(find)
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
        // Written in the open meanwhile, it is sealed afterwards; a sealed or missing one is left alone.
        let q = d.join("b.json");
        write(&q, b"open").unwrap();
        assert_eq!(std::fs::read(&q).unwrap(), b"open");
        assert!(seal_in_place(&q, &[7; 32]) && is_sealed(&std::fs::read(&q).unwrap()));
        let once = std::fs::read(&q).unwrap();
        assert!(seal_in_place(&q, &[7; 32]) && seal_in_place(&d.join("none"), &[7; 32]));
        assert_eq!(std::fs::read(&q).unwrap(), once);
        assert_eq!(std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp")).count(), 0);
        std::fs::remove_file(&q).unwrap();
        // The keyring answers with another key: a copy is kept, a new file starts.
        TEST_KEY.with(|k| k.set(Some([8; 32])));
        assert_eq!(read(&p), Read::Missing);
        let kept = || std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("a.json.unreadable-")).map(|e| std::fs::read(e.path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(kept(), [sealed.clone()]);
        write(&p, b"new").unwrap();
        assert_eq!(read(&p), Read::Data(b"new".to_vec()));
        // An empty list doesn't take the kept copy with it.
        remove(&p);
        assert_eq!(read(&p), Read::Data(b"[]".to_vec()));
        assert_eq!(kept(), [sealed]);
        delete(&p);
        assert!(std::fs::read_dir(&d).unwrap().next().is_none());
        std::fs::remove_dir_all(&d).ok();
    }
}
