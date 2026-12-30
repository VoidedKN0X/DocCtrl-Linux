// SPDX-License-Identifier: GPL-3.0-only
//! Filling in PDF forms: text fields in a dialog, check boxes and radio buttons with a tap, lists
//! in a sheet. The entries stay in DocCtrl until you save a copy of the document. Form scripts
//! (calculations, checks) are never run.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::doc::pdf::{Field, FieldKind, FormChange};
use crate::i18n::t;
use crate::ui::reader::Reader;

pub fn edit(r: &Rc<Reader>, _page: usize, field: &Field) {
    let id = field.id;
    let title = if field.label.is_empty() { t("Form field").to_string() } else { field.label.clone() };
    match &field.kind {
        FieldKind::Check(on) => r.form_changed(FormChange::Button(id, !on)),
        FieldKind::Radio(on) => {
            if !on {
                r.form_changed(FormChange::Button(id, true));
            }
        }
        FieldKind::Text { value, multiline, password, max_len } => {
            let d = adw::AlertDialog::new(Some(&title), None);
            let (getter, focus): (Rc<dyn Fn() -> String>, gtk::Widget) = if *multiline {
                let tv = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).css_classes(["form-text"]).build();
                tv.buffer().set_text(value);
                let sc = gtk::ScrolledWindow::builder().child(&tv).min_content_height(140).max_content_height(260).propagate_natural_height(true).css_classes(["card"]).build();
                d.set_extra_child(Some(&sc));
                let b = tv.buffer();
                (Rc::new(move || b.text(&b.start_iter(), &b.end_iter(), false).to_string()), tv.upcast())
            } else {
                let lb = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
                let e: adw::EntryRow = if *password { adw::PasswordEntryRow::builder().title(t("Value")).build().upcast() } else { adw::EntryRow::builder().title(t("Value")).build() };
                crate::ui::hint::fits(&e);
                e.set_text(value);
                if *max_len > 0 {
                    let max = *max_len as usize;
                    e.connect_changed(move |e| {
                        let s = e.text();
                        if s.chars().count() > max {
                            e.set_text(&s.chars().take(max).collect::<String>());
                        }
                    });
                }
                lb.append(&e);
                d.set_extra_child(Some(&lb));
                let d2 = d.clone();
                e.connect_entry_activated(move |_| {
                    d2.emit_by_name::<()>("response", &[&"ok"]);
                    d2.close();
                });
                let e2 = e.clone();
                (Rc::new(move || e2.text().to_string()), e.upcast())
            };
            d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Done"))]);
            d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
            d.set_default_response(Some("ok"));
            let (weak, old) = (Rc::downgrade(r), value.clone());
            d.connect_response(None, move |_, resp| {
                if resp != "ok" {
                    return;
                }
                let v = getter();
                if v != old {
                    if let Some(r) = weak.upgrade() {
                        r.form_changed(FormChange::Text(id, v));
                    }
                }
            });
            d.present(Some(r.window().widget()));
            focus.grab_focus();
        }
        FieldKind::Choice { items, selected, editable, multiple, text, .. } => {
            if *multiple {
                // Several may be chosen: switches, applied when the sheet closes.
                let (d, list) = crate::ui::actions::sheet(r.window(), Some(&title));
                let chosen = Rc::new(RefCell::new(selected.clone()));
                for (i, it) in items.iter().enumerate() {
                    let c = chosen.clone();
                    let row = crate::ui::widgets::switch_row(it, None, None, selected.contains(&i), move |on| {
                        let mut v = c.borrow_mut();
                        v.retain(|x| *x != i);
                        if on {
                            v.push(i);
                            v.sort();
                        }
                    });
                    list.append(&row);
                }
                let (weak, before) = (Rc::downgrade(r), selected.clone());
                d.connect_closed(move |_| {
                    let v = chosen.borrow().clone();
                    if v != before {
                        if let Some(r) = weak.upgrade() {
                            r.form_changed(FormChange::Choice(id, v));
                        }
                    }
                });
                crate::ui::actions::fit(&list);
                return;
            }
            let mut options: Vec<(i64, String)> = items.iter().enumerate().map(|(i, s)| (i as i64, s.clone())).collect();
            if *editable {
                options.push((-1, t("Something else…").to_string()));
            }
            let current = selected.first().map(|x| *x as i64);
            let (weak, text, title2) = (Rc::downgrade(r), text.clone(), title.clone());
            crate::ui::widgets::choice_sheet(r.window().widget(), &title, options, current, move |v| {
                let Some(r) = weak.upgrade() else { return };
                if v >= 0 {
                    r.form_changed(FormChange::Choice(id, vec![v as usize]));
                    return;
                }
                let weak = Rc::downgrade(&r);
                crate::ui::actions::text_dialog(r.window(), &title2, None, &text, t("Value"), t("Done"), |_| true, move |s| {
                    if let Some(r) = weak.upgrade() {
                        r.form_changed(FormChange::ChoiceText(id, s));
                    }
                });
            });
        }
        FieldKind::Signature => r.window().toast(t("This is a signature field. DocCtrl shows signatures but can't sign.")),
        FieldKind::Push | FieldKind::Unknown => {}
    }
}
