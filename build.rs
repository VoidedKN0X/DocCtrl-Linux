// SPDX-License-Identifier: GPL-3.0-only
//! Bundles the CSS and icons into the binary, and links the C libraries the phone already has:
//! poppler-glib (PDFs) and libarchive (comic book archives and EPUB files).

fn main() {
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "docctrl.gresource");
    for lib in ["poppler-glib", "archive"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
}
