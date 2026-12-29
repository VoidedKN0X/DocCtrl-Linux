// SPDX-License-Identifier: GPL-3.0-only
//! Document properties: what the file says about itself, its pages, and what it allows.

use std::rc::Rc;

use adw::prelude::*;

use crate::doc::pdf;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::reader::Reader;

/// "210 × 297 mm (A4)".
pub fn paper(w: f64, h: f64) -> String {
    let (mw, mh) = ((w / 72.0 * 25.4).round(), (h / 72.0 * 25.4).round());
    let known = [("A3", 297.0, 420.0), ("A4", 210.0, 297.0), ("A5", 148.0, 210.0), ("A6", 105.0, 148.0), ("Letter", 216.0, 279.0), ("Legal", 216.0, 356.0), ("Tabloid", 279.0, 432.0), ("B5", 176.0, 250.0)];
    let name = known.iter().find(|(_, a, b)| ((mw - a).abs() <= 2.0 && (mh - b).abs() <= 2.0) || ((mw - b).abs() <= 2.0 && (mh - a).abs() <= 2.0)).map(|(n, _, _)| *n);
    match name {
        Some(n) => format!("{mw} × {mh} mm ({n})"),
        None => format!("{mw} × {mh} mm"),
    }
}

fn date(secs: i64) -> String {
    crate::ui::util::date_time(secs * 1000, true)
}

fn yes(b: bool) -> &'static str {
    if b { t("Yes") } else { t("No") }
}

pub fn open(r: &Rc<Reader>) {
    let (d, list) = crate::ui::actions::sheet(r.window(), Some(t("Document properties")));
    let add = |title: &str, value: &str| {
        if value.is_empty() {
            return;
        }
        let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(title)).subtitle(gtk::glib::markup_escape_text(value)).subtitle_selectable(true).activatable(false).build();
        row.add_css_class("property");
        row.set_subtitle_lines(0);
        list.append(&row);
    };
    add(t("File name"), r.name());
    add(t("Location"), &r.path().parent().map(|p| p.display().to_string()).unwrap_or_default());
    if let Ok(m) = std::fs::metadata(r.path()) {
        add(t("Size"), &crate::ui::util::size(m.len()));
    }
    add(t("Pages"), &r.pages().to_string());
    if let Some((w, h)) = r.sizes().first() {
        if r.kind() == crate::doc::Kind::Pdf {
            add(t("Page size"), &paper(*w, *h));
        } else {
            add(t("Picture size"), &format!("{} × {} px", *w as i64, *h as i64));
        }
    }
    let Some(info) = r.info().cloned() else {
        crate::ui::actions::fit(&list);
        return;
    };
    let (weak, list2) = (Rc::downgrade(r), list.clone());
    let _ = d;
    rt::spawn_local(async move {
        let Some(p) = info.props().await else { return };
        let Some(r) = weak.upgrade() else { return };
        let add = |title: &str, value: &str| {
            if value.is_empty() {
                return;
            }
            let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(title)).subtitle(gtk::glib::markup_escape_text(value)).subtitle_selectable(true).activatable(false).build();
            row.set_subtitle_lines(0);
            list2.append(&row);
        };
        add(t("Title"), p.title.as_deref().unwrap_or(""));
        add(t("Author"), p.author.as_deref().unwrap_or(""));
        add(t("Subject"), p.subject.as_deref().unwrap_or(""));
        add(t("Keywords"), p.keywords.as_deref().unwrap_or(""));
        add(t("Made with"), p.creator.as_deref().unwrap_or(""));
        add(t("PDF producer"), p.producer.as_deref().unwrap_or(""));
        add(t("Created"), &p.created.map(date).unwrap_or_default());
        add(t("Modified"), &p.modified.map(date).unwrap_or_default());
        add(t("PDF version"), p.version.as_deref().unwrap_or(""));
        add(t("Password protected"), yes(r.protected()));
        add(t("Optimised for the web"), yes(p.linearized));
        if p.fields > 0 {
            add(t("Form fields"), &p.fields.to_string());
        }
        if p.attachments > 0 {
            add(t("Attached files"), &p.attachments.to_string());
        }
        let allowed: Vec<&str> = [(pdf::PERM_PRINT, t("printing")), (pdf::PERM_COPY, t("copying text")), (pdf::PERM_MODIFY, t("changes")), (pdf::PERM_NOTES, t("notes")), (pdf::PERM_FILL, t("filling in forms"))].iter().filter(|(b, _)| p.permissions & b != 0).map(|(_, n)| *n).collect();
        add(t("The document allows"), &if allowed.is_empty() { t("nothing beyond reading").to_string() } else { allowed.join(", ") });
        add(t("Scripts"), t("Never run: DocCtrl has no JavaScript engine and no network"));
        let _ = f;
        crate::ui::actions::fit(&list2);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn paper_names() {
        assert_eq!(super::paper(595.0, 842.0), "210 × 297 mm (A4)");
        assert_eq!(super::paper(612.0, 792.0), "216 × 279 mm (Letter)");
        assert_eq!(super::paper(842.0, 595.0), "297 × 210 mm (A4)");
    }
}
