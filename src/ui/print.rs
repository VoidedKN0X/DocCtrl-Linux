// SPDX-License-Identifier: GPL-3.0-only
//! Printing through GTK's print dialog, when the phone has a printer set up (the menu item only
//! shows then). Pages are drawn by poppler for printing, with filled-in form fields.

use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::reader::Reader;

pub fn print(r: &Rc<Reader>) {
    if r.print_doc_missing() {
        r.window().toast(t("Only PDFs can be printed"));
        return;
    }
    let op = gtk::PrintOperation::new();
    op.set_n_pages(r.pages() as i32);
    op.set_job_name(r.name());
    op.set_embed_page_setup(true);
    op.set_use_full_page(false);
    let weak = Rc::downgrade(r);
    op.connect_draw_page(move |_, ctx, n| {
        let Some(r) = weak.upgrade() else { return };
        let (w, h) = r.sizes().get(n as usize).copied().unwrap_or((612.0, 792.0));
        let cr = ctx.cairo_context();
        let (pw, ph) = (ctx.width(), ctx.height());
        let s = (pw / w).min(ph / h);
        cr.translate((pw - w * s) / 2.0, (ph - h * s) / 2.0);
        cr.scale(s, s);
        r.print_page(n as usize, &cr);
    });
    crate::data::lock::expect_return();
    if let Err(e) = op.run(gtk::PrintOperationAction::PrintDialog, Some(r.window().widget())) {
        r.window().toast(e.message());
    }
}
