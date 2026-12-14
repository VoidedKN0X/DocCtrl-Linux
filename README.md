# DocCtrl for Linux phones

**A private, offline viewer for PDFs, e-books and comics, for postmarketOS / Phosh.**

DocCtrl is a native document viewer written in Rust with GTK 4 and libadwaita (no web view, no
emulation), made to replace the GrapheneOS PDF Viewer on a Linux phone. Like that viewer it can't go
online and never runs the scripts a PDF may carry; unlike it, it also reads EPUB books, comic book
archives and pictures, fills in PDF forms and remembers where you were.

Part of the Ctrl series by VKNXWorks, in the Ctrl Tonal look with a slate accent.

## Features

- **PDFs** through poppler, the library the phone's own document viewers use
- **EPUB e-books** as reflowing text: headings, paragraphs, lists, quotes, code and pictures, in a serif
  or sans-serif font at 80 to 175 %, with the book's table of contents, links inside the book, search and
  text selection. Styles, scripts and anything online in a book are ignored
- **Comic books** (CBZ, CBR, CB7, CBT, read with libarchive) and **pictures** (PNG, JPEG, GIF, WebP, BMP,
  TIFF, AVIF, JPEG XL as far as the phone's image loaders go): every picture is a page, in natural name order
- **Smooth continuous scrolling**, or **page by page** with a sideways swipe. Pages are drawn on worker
  threads (each with its own copy of the document): first a small picture of each page in view, then
  sharp 512-pixel tiles of only the part you see, kept in a memory-limited cache. Documents with
  thousands of pages stay fluid (600 pages flown through in 8 seconds at the phone's full frame rate)
- **Pinch to zoom** around your fingers, **double-tap** to zoom in and back, Ctrl + scroll or Ctrl +/−
  with a keyboard; **fit width** or **fit page**; the zoom is remembered per document
- **Fast scroller:** a handle on the right of long documents to fly to any page, and a page number pill
  (tap it to go to a page)
- **All pages:** every page as a small picture in a grid; tap one to go there
- **Go to page** by number or by the document's own page labels (i, ii, A-1, …)
- **Contents:** the document's outline, **bookmarks** of your own (named, per document) and the
  **notes** (comments and highlights) in the document, in one sheet
- **Links:** jumps inside the document at once, with "Back" to where you were; web and e-mail links are
  shown and only open in your browser after you say so (or copy them). Links that would start a program
  or open another file are never followed, and JavaScript is never run
- **Search** with every match highlighted, "3 of 27", next and previous, from the page you're on
- **Select and copy text:** long-press a word, drag the handles, Copy or Whole page
- **Page colours:** normal, **night** (inverted with the colours' hues kept, not pitch black), **sepia**,
  or night only while the app is dark; per document or as the default
- **Rotate** in quarter turns, remembered per document
- **Document properties:** title, author, subject, keywords, creator and producer, dates, PDF version,
  page size (A4, Letter, …), file size, password, web-optimised, form fields, attachments and what the
  document allows
- **Password-protected PDFs:** asks for the password; it's never saved
- **Forms:** fill in text fields (one or more lines), check boxes, radio buttons and lists, then **Save
  a copy**; leaving with unsaved entries asks first. Form scripts never run
- **Annotations** (notes, highlights, stamps, drawings) are shown; tap a note to read it
- **Presentation mode:** full screen, one page at a time fitted to the screen on black; tap or swipe for
  the next page, the left third to go back, F5 / Escape with a keyboard
- **Print** through GTK's print dialog, when the phone has a printer set up (the menu item shows then)
- **Open with** another app (Phosh has no share sheet, so this is also how a document goes elsewhere),
  and **Save a copy**
- **Recent:** the documents you opened, newest first, with a picture of the first page (or the book's
  cover), where you were and how far that is; carry on with a tap. Remove one, or turn recents off
  entirely (then DocCtrl keeps nothing about what you open)
- **Library:** every PDF, e-book and comic in your Documents and Downloads folders and in folders you
  add, newest first or by name, with search
- **Keep the screen on** while reading (optional)
- **Default app:** Settings > Default app makes DocCtrl the viewer for PDFs, or for e-books and comics,
  the same way GNOME Settings does (your mimeapps.list); the desktop entry lists every type it opens
- **App lock:** a PIN of its own (600,000 rounds of PBKDF2, the key in the keyring) with optional
  fingerprint unlock (fprintd), "Lock again" after a time away, and a reset that forgets what the lock
  protects (recents, places, bookmarks)
- **Settings backup:** save and restore DocCtrl's settings as a JSON file (never the PIN, keys,
  recents or bookmarks; privacy settings only get stricter)
- **Look:** theme System / Light / Dark / Black, colour from the wallpaper (the phone's accent) on by
  default, reduce transparency; the floating tab bar, 28-pixel cards and the 20-pixel gutters of the
  Ctrl series; the phone's own fonts
- English, Dutch, French and German

## Privacy

- **No network, enforced by the kernel.** The first thing DocCtrl does is move itself into a network
  namespace of its own (an unprivileged user namespace that maps you to yourself), where there is only
  a loopback device that is down. Nothing in the process, poppler and the image loaders included, can
  reach any network. Settings > Privacy and security > Network says "Blocked by the system". The
  session bus, Wayland and the keyring keep working because they are reached through files in
  `/run/user`. Programs started from the namespace would inherit it, so a tiny helper is forked off
  before the move and stays outside: it only starts the apps you choose (Open with, a web link you
  allowed). Set `DOCCTRL_NETWORK=1` to run without the namespace (debugging)
- **No scripts:** poppler-glib has no JavaScript engine and DocCtrl never runs a document's scripts,
  launch actions or form calculations
- Nothing is uploaded, scanned or indexed; there are no accounts, analytics or crash reports

## Install

On the phone (postmarketOS / Alpine edge, aarch64), the packages it uses (all come with Phosh):

```sh
sudo apk add gtk4.0 libadwaita poppler-glib libarchive gnome-keyring
```

Then download `DocCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the releases, and:

```sh
tar -xzf DocCtrl-Linux-*-aarch64-alpine.tar.gz
cd DocCtrl-Linux-*-aarch64-alpine
sh install.sh
```

It installs into `~/.local` (no root). Open DocCtrl from the app grid (long-press its icon for
**Library**), or open a document with it from another app. To make it your PDF viewer, use Settings >
Default app. Fingerprint unlock needs fprintd with an enrolled finger.

## Build

On a PC, cross-compiled for the phone (nothing is built on the phone):

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                 # cross-build for the phone
scripts/make-release.sh                          # the release tarball
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
python3 -I scripts/make-test-docs.py /tmp/dc     # synthetic test documents (PDFs, EPUB, CBZ, PNG)
DOCCTRL_TEST_DOCS=/tmp/dc cargo test             # unit tests, and end to end on those documents
DOCCTRL_TEST_MIME=1 cargo test becomes_default   # setting the default app, in a test folder
python3 -I scripts/make-icon.py data/icons/com.vknxworks.DocCtrl.png   # the app icon
python3 -I scripts/i18n.py table . scripts/i18n-res  # translation tables (data/i18n/manual-*.json)
sh scripts/gresource.sh                          # the resource list after adding an icon
```

The tests also check that several render workers can draw one document at the same time (with
`embedded.pdf`, made with `pdftocairo -pdf large.pdf embedded.pdf`, fonts embedded too).

For checking on a device: `DOCCTRL_TEST=1` runs as its own app (`com.vknxworks.DocCtrl.Test`) with its
own keyring items, next to a DocCtrl that's already open; `DOCCTRL_DATA=<dir>` keeps recents, settings,
thumbnails and the lock state in a test folder; `DOCCTRL_TAB=library|recent` and
`DOCCTRL_PAGE=you|settings|settings:end|lockon|lockoff|library|open:<file>` open a screen;
`DOCCTRL_READER=<step>,<step>…` runs steps in the document opened (`goto:<n>`, `search:<text>`,
`outline`, `bookmarks`, `pages`, `props`, `present`, `night`, `sepia`, `rotate`, `single`,
`zoom:<x>`, `select`, `link[:web|script]`, `form:<n>`, `tapnote`, `tapfield`, `tap:<x>/<y>`,
`dtap:<x>/<y>`, `menu`, `openwith`, `back`, and `fly:<seconds>`, which flies through the document and
prints how smooth it was); `DOCCTRL_PASSWORD` fills in a password, `DOCCTRL_PIN` enters a PIN,
`DOCCTRL_AUTO=ok` answers the next question, `DOCCTRL_DEBUG=1` prints what happens.

## Licence

GPL-3.0.

## What can't exist on Phosh

**A share sheet:** Phosh has none, so documents go to other apps through **Open with** (which lists
every app that opens the file's type) and **Save a copy**. **Hide in screenshots** and **hide in recent
apps** (as on GrapheneOS): Wayland compositors give apps no way to keep their window out of
screenshots or the app switcher. **The system's own "no network" permission:** Linux has no
per-app internet permission; DocCtrl takes the network away from itself with a network namespace
(see Privacy), which works on postmarketOS because it allows unprivileged user namespaces. On a system
that doesn't, DocCtrl says so in Settings and simply has no network code. **Printing:** GTK's print
dialog needs a print backend (CUPS) and a printer; postmarketOS has none by default, so Print only
shows when GTK finds a printer, and network printers that GTK would reach directly (without CUPS)
aren't reachable from inside the namespace. **Signing PDFs:** poppler shows signature fields but DocCtrl
can't sign. **Rendering EPUB styles exactly:** there's no web engine, so a book's CSS (fonts, colours,
page layout) is replaced by DocCtrl's own clean text layout. **CBR comics** need libarchive's RAR
reader (RAR 5 archives with solid compression may not open). **A background blur under the tab bar:**
GTK can't blur what lies under a widget, so the bar is see-through without blur.
