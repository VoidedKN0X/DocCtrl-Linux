#!/bin/sh
# Build DocCtrl for the phone here, then install it into the phone user's ~/.local (no root
# needed): binary, app-grid entry and icon. A running DocCtrl keeps going (it picks up the new
# binary next time it starts).
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
PROFILE="${PROFILE:-release}"
T="${CARGO_TARGET_DIR:-target}"
sh scripts/build-phone.sh --profile "$PROFILE"
tar -cf - -C "$T"/aarch64-unknown-linux-musl/"$PROFILE" docctrl -C "$PWD/data" com.vknxworks.DocCtrl.desktop -C "$PWD/data/icons" com.vknxworks.DocCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/docctrl" ~/.local/bin/docctrl.new && mv -f ~/.local/bin/docctrl.new ~/.local/bin/docctrl
  sed "s#^Exec=docctrl#Exec=$HOME/.local/bin/docctrl#" "$d/com.vknxworks.DocCtrl.desktop" > ~/.local/share/applications/com.vknxworks.DocCtrl.desktop
  install -m 644 "$d/com.vknxworks.DocCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  echo "installed: ~/.local/bin/docctrl"'
