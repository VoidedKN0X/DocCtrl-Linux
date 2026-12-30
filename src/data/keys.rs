// SPDX-License-Identifier: GPL-3.0-only
//! The keyring (gnome-keyring through org.freedesktop.secrets), the Linux stand-in for the Android
//! Keystore. DocCtrl keeps only the app lock's items there: the PIN-wrapped lock key and the copy
//! fingerprint unlock releases. Test runs (DOCCTRL_TEST=1) use items of their own.

use super::guard::Secret;

/// Keyring items of test runs are kept apart from the real ones.
pub fn kind(k: &str) -> String {
    if crate::test_mode() { format!("{k}-test") } else { k.to_string() }
}

/// How long a call to the keyring may take.
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// The keyring item [k] of this app, through the series' one keyring function. A keyring service
/// that never answers (or waits on a prompt nobody sees) must not hang the app: 15 seconds, then
/// without it (None).
async fn keyring(k: &str, what: Secret) -> Option<Option<Vec<u8>>> {
    tokio::time::timeout(WAIT, super::guard::keyring(crate::app_id(), &kind(k), what)).await.ok()?.ok()
}

/// The secret of item [k]; None when there is none or the keyring can't be reached.
pub async fn get(k: &str) -> Option<Vec<u8>> {
    keyring(k, Secret::Get).await?
}

/// Like [get], but a keyring that didn't answer (Err) isn't the same as one that has no such item (None).
pub async fn find(k: &str) -> Result<Option<Vec<u8>>, ()> {
    keyring(k, Secret::Get).await.ok_or(())
}

/// [find] for the PIN that was typed: without [WAIT]. Every step has its own limit in guard.rs, and the question about
/// the keyring's password stays up for two minutes, so there is time to type it.
pub async fn find_for_pin(k: &str) -> Result<Option<Vec<u8>>, ()> {
    super::guard::keyring(crate::app_id(), &kind(k), Secret::Get).await
}

/// Stores (or replaces) item [k].
pub async fn put(k: &str, label: &str, value: Vec<u8>) -> bool {
    keyring(k, Secret::Put { label: label.to_string(), value }).await.is_some()
}

/// Deletes item [k] (only DocCtrl's own items, of this mode: real or test).
pub async fn delete(k: &str) {
    keyring(k, Secret::Delete).await;
}
