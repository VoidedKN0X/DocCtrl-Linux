# Changelog

What changed in each release of DocCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/DocCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.DocCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.26 (2027-01-02)

**Improved:** With the phone on its side and the keyboard open, the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date. A file that is being saved for the first time at the very moment it is read is no longer taken for a damaged one.

## v1.0.25 (2026-12-31)

**Fixed:** **The app could, rarely, close by itself while a window to choose or save a file closed (a fault in GTK).** It no longer does.

Tested on a PC with the phone's system: every setting changed and kept after ending the app. On a Fairphone 6: the update from 1.0.24 with a PIN, a wrong and the right PIN, and locking again.

## v1.0.24 (2026-12-31)

**Fixed:** **The page number over a document** ("1 / 4") is solid now. It was so see-through that it couldn't be read over text.

**The menu button in the reader** has the same round corners as the buttons beside it.

Tested on a PC with the phone's system and made-up documents: the page number on white and on dark pages, in the light and the dark look and in double text size; a PDF and an e-book in a window 360 px wide in larger text. On a Fairphone 6: the update from 1.0.23 with a PIN, a wrong and the right PIN, the page number over a PDF.

## v1.0.23 (2026-12-30)

**New: "Try again" for the recent documents.** When the phone's keyring is shut, the page of the recent documents can ask for its password once more. The list comes back by itself after you typed it.

**Fixed: "Forgot PIN?" asks the keyring first.** When the keyring stayed shut, the recent documents, bookmarks and reading places were already gone although the app lock stayed on. Now nothing is erased until the keyring is open.

**Better: large text.** Sheets are no wider than the screen, hints in text fields fit, and the text on the PIN page keeps clear of the edges.

Tested on a Fairphone 6: updating over 1.0.22 with an app PIN, a wrong and a right PIN, five starts from the lock page, and large text. The keyring's question was tried in the same system on a PC, with a password typed after 25 seconds. Turning the phone itself and a finger on the screen were not tried.

## v1.0.22 (2026-12-30)

**Fixed:** DocCtrl crashed every time you left "Present".

**Fixed:** an e-book could jump back to its start when you opened it again. It happened when the top of the screen stood between two paragraphs.

**Fixed:** if you opened a document before the phone's keyring was unlocked, its bookmarks, page, zoom and page colours could be lost. They now come back by themselves as soon as the keyring answers. A bookmark you add in the meantime is kept too, and DocCtrl tells you to leave it open until it's saved.

**Fixed:** a PIN typed while the phone asks for the keyring's password now says "Waiting for the keyring", and DocCtrl opens by itself after the answer.

**Better with large text:** the page number under the title, the date in the library, the search field, the bar for selected text and the menu's German entries are no longer cut off.

Checked on a PC with the phone's system and made-up documents: a document and an e-book opened while the keyring waits for its password, with bookmarks added and taken away in the meantime, and after a restart; the app lock with both keyring services; the menus, sheets and 13 pages in German and French with large text and with long names; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated over 1.0.21 with an app PIN and a document with bookmarks, a wrong and the right PIN, five starts, "Present" opened and left, and an e-book opened again three times at its place. Not tried: a real finger on the screen.

## v1.0.21 (2026-12-30)

**Fixed:** a damaged picture could leave DocCtrl on a spinner without end and keep the phone busy until the app was closed. The same could happen with a damaged picture inside a comic or a book.

**Changed:** JPEG XL pictures are no longer opened, because the system's reader for them can get stuck. DocCtrl says "JPEG XL pictures can't be shown", on the page itself in a comic or a book. All other pages open as before.

**Fixed:** with the phone on its side, "Wrong PIN" was out of sight when you had scrolled down to the last digits. The page now goes back to its top after a wrong PIN.

Checked on a PC with the phone's system: damaged pictures alone, in a comic and in a book, with ordinary ones between them; 13 pages in German and French with large text and with long names; the lock page on its side; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated over 1.0.20 with an app PIN, "Forgot PIN?" refused and confirmed with a stand-in for the phone's question, and a comic of 50 pages with an AVIF page. Not tried: damaged pictures on the phone itself, the phone's own password question with a real password, and a real finger on the screen.

## v1.0.20 (2026-12-29)

**Changed:** "Forgot PIN?" on the lock screen asks for your phone's password before the app forgets your recent documents, bookmarks and reading places. A wrong password, or closing the question, deletes nothing.

**Fixed:** with a keyboard, Esc closes a document right after it was opened, and Enter on the PIN page always gives the PIN.

**Fixed:** with large text, page titles and headings go over two lines instead of being cut off, and the profile page fits the screen in German.

Checked on a PC with the phone's system: "Forgot PIN?" with a wrong and a closed question, with a fingerprint during the question, and with two taps at once (nothing was deleted each time), and confirmed (the recent documents and their pictures were gone, the documents themselves were not touched). 200 starts one after another, half of them with the app lock on. On a Fairphone 6: updated over 1.0.19 with an app PIN, and "Forgot PIN?" refused and confirmed with a stand-in for the phone's question. Not tried: the phone's own password question with a real password, and a real finger on the screen.

## v1.0.19 (2026-12-29)

With "Page by page" on, a swipe to the right now goes to the previous page; before, it left the document. From the left edge you still go back to the list. "Document properties" and "Book details" also scroll when you start on one of their texts, and the symbol on the profile page keeps its size with the phone on its side. Tested with a real touch on a PC with the phone's system, with a PDF, a comic and an e-book; on a Fairphone 6 both sheets, the library and the update from 1.0.18 with PIN unlock and a restart were checked, with a mouse pointer instead of a finger.

## v1.0.18 (2026-12-29)

**Fixed: with the phone on its side, what you type stays in sight above the keyboard.** The library's search, the fields of a PDF form and the question for a document's password move into view when the keyboard leaves little room, and the PIN page can be scrolled there. The menu of a document is no taller than the screen when you turn the phone. Tested on a PC with the phone's system, with made-up documents: every page upright and on its side, also in large text, finding words in a PDF and in an e-book, and 100 starts in a row. On a Fairphone 6: the update from 1.0.17 with a PIN, lock and unlock, documents open as before, and the main pages in large text. Not tried: a real finger, and turning the phone itself.

## v1.0.17 (2026-12-28)

**Fixed: your app lock's PIN is only changed when the new one was really saved.** The app lock's PIN is kept more carefully: when the phone's storage is full or its keyring doesn't take a new PIN, DocCtrl says so and your old PIN keeps working, and your PIN and your list of documents stay when the phone's keyring service, gnome-keyring, is replaced by its successor oo7. A rare case in which the app wouldn't have opened is gone; it was found in another Ctrl app and never seen in DocCtrl. With large text the profile page is no longer wider than the screen. Tested on a PC with the phone's system, with made-up documents: a full storage, the change of keyring service, "Forgot PIN?" and 100 starts in a row. On a Fairphone 6: the update from 1.0.16 with a PIN, and documents open as before. Not tried: a real finger, and turning the phone itself.

## v1.0.16 (2026-12-28)

**Fixed: "Went to page …" with the button "Back" shows again after you follow a link in a document or tap a line in its contents.** It had been gone since 1.0.12. "Back" returns to exactly the place you came from, also when zoomed in. After two jumps in a row you see the message of the last one, and it goes away when you leave the document. With large text its button is whole, under the text. With a mouse, a click on a link in a document opens it and text you select stays selected; both didn't work before. At twice the text size the empty Recent page is no longer wider than the screen. Tried on a PC with the phone's system and on a Fairphone 6, with made-up documents; not with a real finger.

## v1.0.15 (2026-12-27)

Leaving Settings while DocCtrl asked for your finger could still turn fingerprint unlock on. The question now ends when you leave the page. (Seen on a Fairphone 6 with a stand-in fingerprint reader; not tried with a real finger.)

- A picture that says it is larger than 110 megapixels isn't opened any more, also inside a book or a comic; you read "This picture is too large to show here". A small file can claim any size, and opening it could take all of the phone's memory, going by the code.
- **Changed:** pictures of a rare kind (PNM) inside a book or a comic aren't shown any more; "Can't show this picture" stands there, because their size can't be checked first.

## v1.0.14 (2026-12-26)

Saving a filled-in PDF form over the original could leave an empty file. It happened when you changed a field, went back, chose "Save a copy" and picked the original's own name. The document was lost then, also when you picked a link to it. Only filled-in forms saved over the original were concerned (seen on a PC with the phone's system). Now the copy is made whole first and then put in the original's place in one step. When it can't be saved, for example because the storage is full or the folder is read only, DocCtrl says so and the original stays as it was.

The "More" menu of an open document works again. Every line in it was grey: contents and bookmarks, all pages, page colours, "Open with", "Save a copy", properties, and bigger or smaller text in books.

A folder you made read only stays read only for DocCtrl too.

When a fingerprint is added to or removed from your phone, fingerprint unlock turns off, and the lock page says so. If you unlock with a fingerprint, you enter your PIN once after this update. The fingerprint reader is given back when you leave DocCtrl, and the question comes back by itself when you return. The PIN pages in Settings have a back button, and the dots of a long PIN fit the screen in large text. In questions, the buttons show their whole text. A screen reader now says the name of the delete key on the PIN page. A click with a mouse on a scanned page no longer says that there is no text to select.

Tried on a Fairphone 6 with made-up documents and a stand-in fingerprint reader: a filled-in form and a book saved over themselves, a form of 100 MB too, the menu of a PDF, a book and a comic, the update with a PIN. Tried on a PC with the phone's system: a full storage, a read-only folder and disk, links, every line of the menu, large text. Not tried: a document that doesn't fit in the memory, and a real finger.

## v1.0.13 (2026-12-26)

**Fixed:** When something can't be saved, for example because the phone's storage is full, DocCtrl says so. Saving settings to a file no longer cuts an older file short when the storage is full. Turning on "Unlock with fingerprint" asks for your PIN first. When you leave the PIN page in Settings while the PIN is being checked, nothing is turned on or off afterwards, and when DocCtrl locks while the lock is being turned off, it stays locked. Checked with made-up documents on a Fairphone 6 and on a PC with the phone's system (the full storage only on the PC). Not tried: a real finger.

## v1.0.12 (2026-12-25)

**Fixed:** the recent page says when your list can't be opened instead of 'Nothing read yet', and the list comes back by itself. A settings file is no longer saved without a word when something in it is missing. Damaged files are kept and mentioned, and the app lock stays on. **New:** short vibrations in the same places as on Android, following the phone's feedback setting. Seen on a phone with made-up documents: the update with a PIN, damaged files, a keyring that doesn't answer, saving and restoring settings, and 'Forgot PIN?'. The vibrations themselves were not felt by anyone yet.

## v1.0.11 (2026-12-24)

**Fixed:** If your phone's keyring doesn't answer, DocCtrl now says that your PIN couldn't be checked. Going by the code, it could be counted as a wrong PIN before. Turning off the app lock or "Forgot PIN?" then leaves the lock on, with your recent documents kept, until the keyring answers. After wrong PINs, a wait that is over no longer starts again when you open DocCtrl again.

## v1.0.10 (2026-12-23)

The app lock's settings now say correctly that your phone checks the fingerprint.

## v1.0.9 (2026-12-23)

Fixed: tapping a chapter in an e-book's contents ended the app. Forgot the PIN: recent documents, bookmarks and reading places are now deleted before the lock comes off, asked twice, and an interrupted reset is finished at the next start; your documents are not touched.

## v1.0.8 (2026-12-22)

Searching in an EPUB book: typing a space puts a space in the search instead of turning the page.

## v1.0.7 (2026-12-22)

If the keyring does not answer at start, the app no longer makes a new key in place of the one your saved data is sealed with; it waits and tries again next time.

## v1.0.6 (2026-12-22)

Tapping the tab you are already on scrolls its list back to the top.

## v1.0.4 (2026-12-16)

The app lock is harder to get around: the PIN is also tied to a secret in the phone's keyring, the lock stays on when its settings file is removed and the app locks when the phone's screen locks. PINs of 10 to 12 digits fit on the lock screen.

## v1.0.3 (2026-12-16)

Privacy and polish: data the app keeps (history, recents, saved forecasts and similar) is now encrypted at rest with a key in your keyring; GalleryCtrl no longer leaves thumbnails of vaulted or deleted photos behind; lower idle CPU in SkyCtrl; layout fixes found in the final review.

## v1.0.2 (2026-12-15)

Built by GitHub Actions from this repository's code.

## v1.0.1 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.0 (2026-12-14)

First release.
