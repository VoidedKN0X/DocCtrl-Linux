// SPDX-License-Identifier: GPL-3.0-only
//! "Save a copy" to a file the user chose, which can be the open document itself (also through a link, or under
//! another name). The copy is made whole beside it and then put in its place in one step, so the document that is
//! being read, or an older file there, is never emptied first.

use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Whether both are one and the same file, whatever their names are.
fn same(a: &Path, b: &Path) -> bool {
    let id = |m: Metadata| (m.dev(), m.ino());
    a.metadata().ok().map(id).is_some_and(|a| b.metadata().ok().map(id) == Some(a))
}

/// Writes `content` to `chosen`. `source` is the open document: if that is the same file and it can't be replaced in
/// one step, nothing is written. `check` looks at the finished copy before it is put in its place.
pub fn write(source: &Path, chosen: &Path, content: &mut dyn Read, check: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    // A link stays a link: what it leads to is replaced.
    let to = chosen.canonicalize().unwrap_or_else(|_| chosen.to_path_buf());
    let old = to.metadata().ok();
    let straight = |content: &mut dyn Read, why: String| {
        if same(source, &to) {
            return Err(why);
        }
        let done = File::create(&to).map_err(|e| e.to_string()).and_then(|f| fill(f, content)).and_then(|_| check(&to));
        if done.is_err() && old.is_none() {
            let _ = std::fs::remove_file(&to);
        }
        done
    };
    if old.as_ref().is_some_and(|m| !m.is_file()) {
        return straight(content, String::new());
    }
    // (A name may be 255 bytes long.)
    let name: String = to.file_name().ok_or_else(String::new)?.to_string_lossy().chars().take(50).collect();
    let beside = to.with_file_name(format!(".{name}.unfinished-copy"));
    // (What a copy that was cut off left.)
    let _ = std::fs::remove_file(&beside);
    let f = match File::options().write(true).create_new(true).open(&beside) {
        Ok(f) => f,
        Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => return Err(e.to_string()),
        Err(e) => return straight(content, e.to_string()),
    };
    let beside = Beside(beside);
    if let Some(old) = &old {
        // An older file keeps its rights. One that isn't this user's can't be replaced without becoming theirs.
        let kept = (|| {
            let new = f.metadata()?;
            if new.uid() != old.uid() || new.gid() != old.gid() {
                return Err(ErrorKind::PermissionDenied.into());
            }
            f.set_permissions(old.permissions())
        })();
        if let Err(e) = kept {
            return straight(content, e.to_string());
        }
    }
    fill(f, content)?;
    check(&beside.0)?;
    std::fs::rename(&beside.0, &to).map_err(|e| e.to_string())
}

/// All of it, to the disk.
fn fill(mut f: File, content: &mut dyn Read) -> Result<(), String> {
    std::io::copy(content, &mut f).map_err(|e| e.to_string())?;
    match f.sync_all() {
        // Some network folders don't know this.
        Err(e) if !matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// The unfinished copy: goes when anything fails. (Once it is in its place, nothing has this name.)
struct Beside(PathBuf);
impl Drop for Beside {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A copy of the file as it is. Over itself there is nothing to do.
pub fn copy(source: &Path, chosen: &Path) -> Result<(), String> {
    let mut from = File::open(source).map_err(|e| e.to_string())?;
    if same(source, chosen) {
        return Ok(());
    }
    write(source, chosen, &mut from, &|_| Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const DOC: &[u8] = b"a whole document";
    const FINE: &dyn Fn(&Path) -> Result<(), String> = &|_| Ok(());

    /// A folder with a document, a link to it and a second name of it.
    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("save-copy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("doc.cbz");
        std::fs::write(&f, DOC).unwrap();
        symlink(&f, d.join("link")).unwrap();
        std::fs::hard_link(&f, d.join("second")).unwrap();
        (d, f)
    }

    fn count(d: &Path) -> usize {
        std::fs::read_dir(d).unwrap().count()
    }

    #[test]
    fn over_itself_the_document_stays() {
        let (d, f) = folder("itself");
        for n in ["doc.cbz", "link", "second", "./doc.cbz"] {
            copy(&f, &d.join(n)).unwrap();
            assert_eq!(std::fs::read(&f).unwrap(), DOC, "{n}");
        }
        assert!(d.join("link").is_symlink());
        assert_eq!(count(&d), 3);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_changed_one_replaces_it_in_one_step() {
        for n in ["doc.cbz", "link", "second"] {
            let (d, f) = folder("changed");
            std::fs::set_permissions(&f, Permissions::from_mode(0o640)).unwrap();
            let mut reading = File::open(&f).unwrap();
            let check = |p: &Path| {
                assert_eq!(std::fs::read(p).unwrap(), b"filled in");
                assert_eq!(std::fs::read(&f).unwrap(), DOC, "whole until the copy is");
                Ok(())
            };
            write(&f, &d.join(n), &mut &b"filled in"[..], &check).unwrap();
            assert_eq!(std::fs::read(d.join(n)).unwrap(), b"filled in", "{n}");
            assert!(d.join("link").is_symlink());
            assert_eq!(d.join(n).metadata().unwrap().mode() & 0o777, 0o640);
            let mut old = vec![];
            reading.read_to_end(&mut old).unwrap();
            assert_eq!(old, DOC, "who still reads it reads the old one");
            assert_eq!(count(&d), 3);
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn a_copy_that_fails_leaves_everything() {
        struct Breaks(bool);
        impl Read for Breaks {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(ErrorKind::StorageFull.into());
                }
                b[0] = b'x';
                Ok(1)
            }
        }
        let (d, f) = folder("fails");
        std::fs::write(d.join("older"), "older").unwrap();
        let whole = |entries| {
            assert_eq!(std::fs::read(&f).unwrap(), DOC);
            assert_eq!(std::fs::read(d.join("older")).unwrap(), b"older");
            assert_eq!(count(&d), entries);
        };
        for n in ["doc.cbz", "link", "second", "older", "new"] {
            assert!(write(&f, &d.join(n), &mut Breaks(false), FINE).is_err(), "{n}");
            assert!(write(&f, &d.join(n), &mut &b"damaged"[..], &|_| Err("damaged".into())).is_err(), "{n}");
            whole(4);
        }
        assert!(copy(&d.join("missing"), &d.join("older")).is_err());
        whole(4);
        // A folder in the way stands for a place that doesn't take a second file (this also holds for root).
        for n in ["doc.cbz", "older", "new"] {
            std::fs::create_dir_all(d.join(format!(".{n}.unfinished-copy/x"))).unwrap();
        }
        for n in ["doc.cbz", "link"] {
            assert!(write(&f, &d.join(n), &mut &b"2"[..], FINE).is_err(), "never over the document itself");
        }
        whole(7);
        assert!(write(&f, &d.join("new"), &mut Breaks(false), FINE).is_err());
        whole(7);
        copy(&f, &d.join("older")).unwrap();
        assert_eq!(std::fs::read(d.join("older")).unwrap(), DOC, "another file: straight, as before");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
