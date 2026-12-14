// SPDX-License-Identifier: GPL-3.0-only
//! Reading files out of archives with libarchive (already on the phone): comic book archives
//! (CBZ zip, CBR rar, CB7 7-zip, CBT tar) and EPUB books (zip).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

#[allow(non_camel_case_types)]
type archive = c_void;
#[allow(non_camel_case_types)]
type archive_entry = c_void;

unsafe extern "C" {
    fn archive_read_new() -> *mut archive;
    fn archive_read_support_filter_all(a: *mut archive) -> c_int;
    fn archive_read_support_format_all(a: *mut archive) -> c_int;
    fn archive_read_open_filename(a: *mut archive, name: *const c_char, block: usize) -> c_int;
    fn archive_read_next_header(a: *mut archive, e: *mut *mut archive_entry) -> c_int;
    fn archive_read_data(a: *mut archive, buf: *mut c_void, size: usize) -> isize;
    fn archive_read_free(a: *mut archive) -> c_int;
    fn archive_entry_pathname_utf8(e: *mut archive_entry) -> *const c_char;
    fn archive_entry_pathname(e: *mut archive_entry) -> *const c_char;
    fn archive_entry_filetype(e: *mut archive_entry) -> libc::mode_t;
}

const OK: c_int = 0;
const EOF: c_int = 1;
const WARN: c_int = -20;
const S_IFREG: libc::mode_t = 0o100000;

struct Reader(*mut archive);
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { archive_read_free(self.0) };
    }
}

fn open(path: &Path) -> Option<Reader> {
    let a = unsafe { archive_read_new() };
    if a.is_null() {
        return None;
    }
    let r = Reader(a);
    let name = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    unsafe {
        archive_read_support_filter_all(a);
        archive_read_support_format_all(a);
        if archive_read_open_filename(a, name.as_ptr(), 64 * 1024) != OK {
            return None;
        }
    }
    Some(r)
}

/// An entry being read: its data, up to a limit.
pub struct Entry<'a> {
    r: &'a Reader,
    /// Reading the data failed part-way (a cut-off or corrupt archive).
    failed: &'a std::cell::Cell<bool>,
}

impl Entry<'_> {
    /// Up to [max] bytes of the entry (all of it when it's smaller).
    pub fn read(&mut self, max: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        while out.len() < max {
            let want = buf.len().min(max - out.len());
            let n = unsafe { archive_read_data(self.r.0, buf.as_mut_ptr() as *mut c_void, want) };
            if n < 0 {
                self.failed.set(true);
                break;
            }
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n as usize]);
        }
        out
    }
}

/// Goes through the regular files in the archive in their stored order; [f] gets each name and
/// can read it, and returns false to stop. False when the archive can't be read at all.
pub fn walk(path: &Path, f: impl FnMut(&str, &mut Entry) -> bool) -> bool {
    walk_checked(path, f).0
}

/// [walk], and whether the archive turned out damaged on the way (cut off, or an entry that can't be
/// read to its end): (readable at all, damaged).
pub fn walk_checked(path: &Path, mut f: impl FnMut(&str, &mut Entry) -> bool) -> (bool, bool) {
    let Some(r) = open(path) else { return (false, false) };
    let failed = std::cell::Cell::new(false);
    let mut any = false;
    loop {
        let mut e: *mut archive_entry = std::ptr::null_mut();
        let rc = unsafe { archive_read_next_header(r.0, &mut e) };
        if rc != OK && rc != WARN {
            // Anything but the regular end: the archive stops early.
            return (any, failed.get() || (any && rc != EOF));
        }
        any = true;
        if unsafe { archive_entry_filetype(e) } & 0o170000 != S_IFREG {
            continue;
        }
        let mut p = unsafe { archive_entry_pathname_utf8(e) };
        if p.is_null() {
            p = unsafe { archive_entry_pathname(e) };
        }
        if p.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string();
        let mut entry = Entry { r: &r, failed: &failed };
        if !f(&name, &mut entry) {
            return (true, failed.get());
        }
    }
}


/// One file out of the archive, at most [max] bytes.
pub fn read(path: &Path, name: &str, max: usize) -> Option<Vec<u8>> {
    let mut out = None;
    walk(path, |n, e| {
        if n == name {
            out = Some(e.read(max));
            return false;
        }
        true
    });
    out
}

/// Sorts names the way people count: "page 2" before "page 10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = x.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    x.next();
                }
                let mut nb = String::new();
                while let Some(c) = y.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    y.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then(ta.cmp(tb));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["p10.jpg", "p2.jpg", "P1.jpg", "p02b.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["P1.jpg", "p2.jpg", "p02b.jpg", "p10.jpg"]);
    }
}
