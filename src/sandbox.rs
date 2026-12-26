// SPDX-License-Identifier: GPL-3.0-only
//! No network, enforced by the kernel (the GrapheneOS PDF viewer has no INTERNET permission; this
//! is the Linux equivalent). Before anything else runs, DocCtrl moves itself into a network
//! namespace of its own (an unprivileged user namespace mapping you to yourself), which has only
//! a loopback device that is down: no socket of this process or of anything it loads (poppler,
//! image loaders) can reach any network, local or not. The desktop keeps working: the session
//! bus, Wayland and the keyring are reached through files in /run/user, not the network.
//!
//! Programs started from a namespace inherit it, so a browser opened for a link would have no
//! network either. A small helper is forked off first, before the move, and stays outside: it
//! only ever starts the apps you choose ("Open with", links you allowed), through a pipe.

use std::io::{BufRead, Write};
use std::os::fd::FromRawFd;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static BLOCKED: AtomicBool = AtomicBool::new(false);
static HELPER: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Whether the network is cut off for DocCtrl (false when the kernel doesn't allow user
/// namespaces, or with DOCCTRL_NETWORK=1 for debugging).
pub fn network_blocked() -> bool {
    BLOCKED.load(Ordering::SeqCst)
}

fn write_file(path: &str, text: &str) -> bool {
    std::fs::OpenOptions::new().write(true).open(path).and_then(|mut f| f.write_all(text.as_bytes())).is_ok()
}

/// Call first thing in main, while the process still has a single thread.
pub fn enter() {
    if hook!("DOCCTRL_NETWORK").as_deref() == Ok("1") {
        return;
    }
    unsafe {
        let mut fds = [0 as libc::c_int; 2];
        if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return;
        }
        match libc::fork() {
            -1 => {
                libc::close(fds[0]);
                libc::close(fds[1]);
                return;
            }
            0 => {
                libc::close(fds[1]);
                helper(fds[0]);
                libc::_exit(0);
            }
            _ => {
                libc::close(fds[0]);
                *HELPER.lock().unwrap() = Some(std::fs::File::from_raw_fd(fds[1]));
            }
        }
        let (uid, gid) = (libc::getuid(), libc::getgid());
        if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0 {
            return;
        }
        // Map you to yourself, so files, the session bus and the keyring see the same user.
        let ok = write_file("/proc/self/setgroups", "deny") && write_file("/proc/self/uid_map", &format!("{uid} {uid} 1")) && write_file("/proc/self/gid_map", &format!("{gid} {gid} 1"));
        BLOCKED.store(ok && libc::getuid() == uid, Ordering::SeqCst);
        drop_rights();
    }
}

/// The new namespace gives every right over your own files, so also over folders you made read only: those are given up.
unsafe fn drop_rights() {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    // Version 3 has two words each of effective, permitted and inheritable.
    let header = Header { version: 0x2008_0522, pid: 0 };
    let none = [[0u32; 3]; 2];
    unsafe {
        libc::syscall(libc::SYS_capset, &header as *const Header, none.as_ptr());
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong);
    }
}

/// The helper outside the namespace: one request per line, "uri\t<uri>" or "app\t<desktop id>\t<uri>".
fn helper(fd: libc::c_int) {
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
        // Children are never waited for: let the kernel clean them up.
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
    }
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        let parts: Vec<&str> = line.split('\t').collect();
        match parts.as_slice() {
            ["uri", uri] => {
                let _ = gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>);
            }
            ["app", id, uri] => {
                use gio::prelude::*;
                if let Some(app) = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == *id)) {
                    let _ = app.launch_uris(&[uri], None::<&gio::AppLaunchContext>);
                }
            }
            _ => {}
        }
    }
}

fn send(line: &str) -> bool {
    let mut h = HELPER.lock().unwrap();
    match h.as_mut() {
        Some(f) => f.write_all(format!("{line}\n").as_bytes()).is_ok(),
        None => false,
    }
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// Opens [uri] in its default app (the browser for web links), outside the namespace.
pub fn open_uri(uri: &str) -> bool {
    if network_blocked() || HELPER.lock().unwrap().is_some() {
        return send(&format!("uri\t{}", clean(uri)));
    }
    gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>).is_ok()
}

/// Opens [uri] with the app [desktop_id] ("Open with").
pub fn open_with(desktop_id: &str, uri: &str) -> bool {
    if network_blocked() || HELPER.lock().unwrap().is_some() {
        return send(&format!("app\t{}\t{}", clean(desktop_id), clean(uri)));
    }
    use gio::prelude::*;
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == desktop_id)).is_some_and(|a| a.launch_uris(&[uri], None::<&gio::AppLaunchContext>).is_ok())
}

#[cfg(test)]
mod tests {
    #[test]
    fn line_cleaning() {
        assert_eq!(super::clean("a\tb\nc"), "a b c");
    }
}
