#!/bin/sh
# Installs DocCtrl for the current user (no root). Run on the phone, in this folder:  sh install.sh
# Needs GTK, libadwaita, poppler-glib, libarchive and the keyring (all already on postmarketOS
# with Phosh):
#   sudo apk add gtk4.0 libadwaita poppler-glib libarchive gnome-keyring
# A DocCtrl that is running keeps going; the new version starts the next time you open it.
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 docctrl ~/.local/bin/docctrl.new && mv -f ~/.local/bin/docctrl.new ~/.local/bin/docctrl
sed "s#^Exec=docctrl#Exec=$HOME/.local/bin/docctrl#" com.vknxworks.DocCtrl.desktop > ~/.local/share/applications/com.vknxworks.DocCtrl.desktop
install -m 644 com.vknxworks.DocCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
echo "DocCtrl installed. Open it from the app grid, or make it your PDF viewer in its Settings."
