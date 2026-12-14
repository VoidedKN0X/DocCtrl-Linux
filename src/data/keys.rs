// SPDX-License-Identifier: GPL-3.0-only
//! The keyring (gnome-keyring through org.freedesktop.secrets), the Linux stand-in for the Android
//! Keystore. DocCtrl keeps only the app lock's items there: the PIN-wrapped lock key and the copy
//! fingerprint unlock releases. Test runs (DOCCTRL_TEST=1) use items of their own.

use std::collections::HashMap;

/// Keyring items of test runs are kept apart from the real ones.
pub fn kind(k: &str) -> String {
    if crate::test_mode() { format!("{k}-test") } else { k.to_string() }
}

fn attrs(k: &str) -> HashMap<&'static str, String> {
    HashMap::from([("application", crate::app_id().to_string()), ("kind", kind(k))])
}

async fn keyring() -> Option<oo7::Keyring> {
    // A keyring service that never answers (or waits on a prompt nobody sees) must not hang the
    // app: 15 seconds, then without it.
    let wait = std::time::Duration::from_secs(15);
    let kr = tokio::time::timeout(wait, oo7::Keyring::new()).await.ok()?.ok()?;
    let _ = tokio::time::timeout(wait, kr.unlock()).await;
    Some(kr)
}

/// The secret of item [k]; None when there is none or the keyring can't be reached.
pub async fn get(k: &str) -> Option<Vec<u8>> {
    let kr = keyring().await?;
    let items = kr.search_items(&attrs(k)).await.ok()?;
    Some(items.first()?.secret().await.ok()?.to_vec())
}

/// Stores (or replaces) item [k].
pub async fn put(k: &str, label: &str, value: Vec<u8>) -> bool {
    let Some(kr) = keyring().await else { return false };
    kr.create_item(label, &attrs(k), value, true).await.is_ok()
}

/// Deletes item [k] (only DocCtrl's own items, of this mode: real or test).
pub async fn delete(k: &str) {
    if let Some(kr) = keyring().await {
        let _ = kr.delete(&attrs(k)).await;
    }
}
