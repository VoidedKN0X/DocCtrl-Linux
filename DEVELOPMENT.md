# Developing DocCtrl for Linux

Notes for building and testing DocCtrl. For what the app does and how to install it, see
[README.md](README.md).

## Build

On a PC, cross-compiled for the phone (nothing is built on the phone):

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                 # cross-build for the phone
scripts/make-release.sh                          # the release tarball
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
python3 -I scripts/make-test-docs.py /tmp/dc     # synthetic test documents (PDFs, EPUB, CBZ, PNG)
DOCCTRL_TEST_DOCS=/tmp/dc cargo test --features testhooks             # unit tests, and end to end on those documents
DOCCTRL_TEST_MIME=1 cargo test --features testhooks becomes_default   # setting the default app, in a test folder
python3 -I scripts/make-icon.py data/icons/com.vknxworks.DocCtrl.png   # the app icon
python3 -I scripts/i18n.py table . scripts/i18n-res  # translation tables (data/i18n/manual-*.json)
sh scripts/gresource.sh                          # the resource list after adding an icon
```

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.

The tests also check that several render workers can draw one document at the same time (with
`embedded.pdf`, made with `pdftocairo -pdf large.pdf embedded.pdf`, fonts embedded too).

Test hooks exist only in builds with the `testhooks` cargo feature (off by default, never in a
release): `scripts/build-phone.sh --release --features testhooks`, `cargo test --features testhooks`.
For checking on a device: `DOCCTRL_TEST=1` runs as its own app (`com.vknxworks.DocCtrl.Test`) with its
own keyring items, next to a DocCtrl that's already open; `DOCCTRL_NETWORK=1` runs it without its network namespace;
`DOCCTRL_DATA=<dir>` keeps recents, settings,
thumbnails and the lock state in a test folder; `DOCCTRL_TAB=library|recent` and
`DOCCTRL_PAGE=you|settings|settings:end|lockon|lockoff|library|open:<file>` open a screen;
`DOCCTRL_READER=<step>,<step>…` runs steps in the document opened (`goto:<n>`, `search:<text>`,
`outline`, `bookmarks`, `pages`, `props`, `present`, `night`, `sepia`, `rotate`, `single`,
`zoom:<x>`, `select`, `link[:web|script]`, `form:<n>`, `tapnote`, `tapfield`, `tap:<x>/<y>`,
`dtap:<x>/<y>`, `menu`, `openwith`, `back`, and `fly:<seconds>`, which flies through the document and
prints how smooth it was); `DOCCTRL_PASSWORD` fills in a password, `DOCCTRL_PIN` enters a PIN,
`DOCCTRL_AUTO=ok` answers the next question, `DOCCTRL_DEBUG=1` prints what happens.

`DOCCTRL_TEST_FRAMES=12` scrolls the visible list for 4 s after 12 s and prints the frame times
(`CTRL_BLUR=0` turns the blur behind the tab bar off, `CTRL_BLUR_RADIUS=<px>` changes its radius).

`CTRL_FONT_SCALE=1.25` scales every text as the phone's text size setting would (GtkSettings gtk-xft-dpi), for
checking layouts with large text.

### Long runs and large text (test builds)

`DOCCTRL_TEST_SOAK=5` goes back to the first screen and opens the next screen every 5 s, round and round
(`DOCCTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with);
`DOCCTRL_TEST_DOCS=<folder>` adds opening each document in it. `DOCCTRL_TEST_FONT=1.25` or
`CTRL_FONT_SCALE=1.25` scales text like the system's text size and prints `TEST overflow` lines for anything
wider than the window. `CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs).
Run these in a private headless phoc (WLR_BACKENDS=headless, temp HOME/XDG, private D-Bus, throwaway keyring).
