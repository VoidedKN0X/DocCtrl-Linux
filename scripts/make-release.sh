#!/bin/sh
# Builds the phone release tarball: DocCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (docctrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
T="${CARGO_TARGET_DIR:-target}"
sh scripts/build-phone.sh --release
R=$T/release-pkg/DocCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp "$T"/aarch64-unknown-linux-musl/release/docctrl "$R/"
cp data/com.vknxworks.DocCtrl.desktop data/com.vknxworks.DocCtrl.metainfo.xml data/icons/com.vknxworks.DocCtrl.png LICENSE "$R/"
cp scripts/install.sh "$R/install.sh"
chmod +x "$R/install.sh" "$R/docctrl"
tar -czf "$R.tar.gz" -C "$T/release-pkg" "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
