# DocCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/DocCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/DocCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/DocCtrl-Linux?label=release)](https://github.com/VoidedKN0X/DocCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

**A private, offline viewer for PDFs, e-books and comics, for postmarketOS / Phosh.**

DocCtrl is a native document viewer written in Rust with GTK 4 and libadwaita (no web view, no
emulation), made to replace the GrapheneOS PDF Viewer on a Linux phone. Like that viewer it can't go
online and never runs the scripts a PDF may carry; unlike it, it also reads EPUB books, comic book
archives and pictures, fills in PDF forms and remembers where you were.

Part of the Ctrl series by VKNXWorks, in the Ctrl Tonal look with a slate accent.

## Screenshots

<p>
  <img src="data/screenshots/1-recent.png" width="200" alt="Recent documents with the page you were on">
  <img src="data/screenshots/2-pdf.png" width="200" alt="Reading a PDF">
  <img src="data/screenshots/3-e-book.png" width="200" alt="Reading an e-book">
</p>

## Features

- **PDFs** through poppler, the library the phone's own document viewers use
- **EPUB e-books** as reflowing text: headings, paragraphs, lists, quotes, code and pictures, in a serif
  or sans-serif font at 80 to 175 %, with the book's table of contents, links inside the book, search and
  text selection. Styles, scripts and anything online in a book are ignored
- **Comic books** (CBZ, CBR, CB7, CBT, read with libarchive) and **pictures** (PNG, JPEG, GIF, WebP, BMP,
  TIFF, AVIF as far as the phone's image loaders go; not JPEG XL): every picture is a page, in natural name order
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
  entirely (then DocCtrl keeps nothing about what you open). The list (with your places and
  bookmarks) and the first-page pictures are encrypted on the phone (AES-256-GCM, with a key in the
  keyring), as in the Android app; without a keyring they are plain files only you can read
- **Library:** every PDF, e-book and comic in your Documents and Downloads folders and in folders you
  add, newest first or by name, with search
- **Keep the screen on** while reading (optional)
- **Default app:** Settings > Default app makes DocCtrl the viewer for PDFs, or for e-books and comics,
  the same way GNOME Settings does (your mimeapps.list); the desktop entry lists every type it opens
- **App lock:** a PIN of its own (600,000 rounds of PBKDF2, the key in the keyring) with optional
  fingerprint unlock (fprintd), "Lock again" after a time away, and "Forgot PIN?", which asks for your phone's
  password and then forgets what the lock protects (recents, places, bookmarks)
- **Settings backup:** save and restore DocCtrl's settings as a JSON file (never the PIN, keys,
  recents or bookmarks; privacy settings only get stricter)
- **Look:** theme System / Light / Dark / Black, colour from the wallpaper (the phone's accent) on by
  default, reduce transparency; the floating tab bar over a blur of what scrolls under it, 28-pixel cards and the 20-pixel gutters of the
  Ctrl series; the phone's own fonts
- **Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one when you
  hold a word to select text and after a wrong PIN. They follow the phone's own feedback setting
  (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.
- English, Dutch, French and German

## Install

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add docctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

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

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum DocCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify DocCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/DocCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

- **No network, enforced by the kernel.** The first thing DocCtrl does is move itself into a network
  namespace of its own (an unprivileged user namespace that maps you to yourself), where there is only
  a loopback device that is down. Nothing in the process, poppler and the image loaders included, can
  reach any network. Settings > Privacy and security > Network says "Blocked by the system". The
  session bus, Wayland and the keyring keep working because they are reached through files in
  `/run/user`. Programs started from the namespace would inherit it, so a tiny helper is forked off
  before the move and stays outside: it only starts the apps you choose (Open with, a web link you
  allowed)
- **No scripts:** poppler-glib has no JavaScript engine and DocCtrl never runs a document's scripts,
  launch actions or form calculations
- Nothing is uploaded, scanned or indexed; there are no accounts, analytics or crash reports

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/DocCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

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
reader (RAR 5 archives with solid compression may not open).

## Building

See [DEVELOPMENT.md](DEVELOPMENT.md) for building from source.

## Support the project

DocCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/DocCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| **DocCtrl** (this app) | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0.
