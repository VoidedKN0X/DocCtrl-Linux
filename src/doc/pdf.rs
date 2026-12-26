// SPDX-License-Identifier: GPL-3.0-only
//! PDFs through poppler-glib. Every thread that uses a document has its own copy of it: the
//! render workers (see pool.rs) and one "info" worker that answers questions about the document
//! (links, text, search, outline, properties, forms) and keeps the filled-in form fields.
//!
//! Privacy: poppler-glib has no JavaScript engine and DocCtrl never runs a script; "launch"
//! links (start a program) are never followed; nothing here can reach a network.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk::glib;
use gtk::glib::translate::*;

use super::pool::{self, Backend, Control, JobKey, Pixels};
use super::{Rect, Target};

type Ptr = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PRect {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

/// PopplerLinkMapping, PopplerAnnotMapping and PopplerFormFieldMapping share this layout.
#[repr(C)]
struct PMapping {
    area: PRect,
    ptr: Ptr,
}

#[repr(C)]
struct PActionAny {
    ty: c_int,
    title: *mut c_char,
}
#[repr(C)]
struct PActionGoto {
    ty: c_int,
    title: *mut c_char,
    dest: *mut PDest,
}
#[repr(C)]
struct PActionRemote {
    ty: c_int,
    title: *mut c_char,
    file_name: *mut c_char,
    dest: *mut PDest,
}
#[repr(C)]
struct PActionUri {
    ty: c_int,
    title: *mut c_char,
    uri: *mut c_char,
}
#[repr(C)]
struct PDest {
    ty: c_int,
    page_num: c_int,
    left: f64,
    bottom: f64,
    right: f64,
    top: f64,
    zoom: f64,
    named_dest: *mut c_char,
    bits: c_uint,
}

const ACTION_GOTO_DEST: c_int = 2;
const ACTION_GOTO_REMOTE: c_int = 3;
const ACTION_LAUNCH: c_int = 4;
const ACTION_URI: c_int = 5;
const ACTION_NAMED: c_int = 6;
const ACTION_JAVASCRIPT: c_int = 10;
const DEST_XYZ: c_int = 1;
const DEST_FITH: c_int = 3;
const DEST_FITR: c_int = 5;
const DEST_FITBH: c_int = 7;
const DEST_NAMED: c_int = 9;
const ERROR_ENCRYPTED: i32 = 1;

pub const FIND_IGNORE_DIACRITICS: u32 = 1 << 3;
pub const FIND_MULTILINE: u32 = 1 << 4;

pub const PERM_PRINT: u32 = 1;
pub const PERM_MODIFY: u32 = 1 << 1;
pub const PERM_COPY: u32 = 1 << 2;
pub const PERM_NOTES: u32 = 1 << 3;
pub const PERM_FILL: u32 = 1 << 4;

unsafe extern "C" {
    fn poppler_document_new_from_file(uri: *const c_char, password: *const c_char, error: *mut *mut glib::ffi::GError) -> Ptr;
    fn poppler_document_new_from_bytes(bytes: *mut glib::ffi::GBytes, password: *const c_char, error: *mut *mut glib::ffi::GError) -> Ptr;
    fn poppler_document_get_n_pages(doc: Ptr) -> c_int;
    fn poppler_document_get_page(doc: Ptr, index: c_int) -> Ptr;
    fn poppler_document_find_dest(doc: Ptr, name: *const c_char) -> *mut PDest;
    fn poppler_document_get_title(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_author(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_subject(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_keywords(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_creator(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_producer(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_pdf_version_string(doc: Ptr) -> *mut c_char;
    fn poppler_document_get_creation_date_time(doc: Ptr) -> *mut glib::ffi::GDateTime;
    fn poppler_document_get_modification_date_time(doc: Ptr) -> *mut glib::ffi::GDateTime;
    fn poppler_document_is_linearized(doc: Ptr) -> glib::ffi::gboolean;
    fn poppler_document_get_permissions(doc: Ptr) -> c_uint;
    fn poppler_document_get_n_attachments(doc: Ptr) -> c_uint;
    fn poppler_document_save(doc: Ptr, uri: *const c_char, error: *mut *mut glib::ffi::GError) -> glib::ffi::gboolean;
    fn poppler_document_get_form_field(doc: Ptr, id: c_int) -> Ptr;
    fn poppler_page_get_size(page: Ptr, w: *mut f64, h: *mut f64);
    fn poppler_page_render(page: Ptr, cairo: *mut gtk::cairo::ffi::cairo_t);
    fn poppler_page_render_for_printing(page: Ptr, cairo: *mut gtk::cairo::ffi::cairo_t);
    fn poppler_page_get_label(page: Ptr) -> *mut c_char;
    fn poppler_page_get_text(page: Ptr) -> *mut c_char;
    fn poppler_page_get_text_layout(page: Ptr, rects: *mut *mut PRect, n: *mut c_uint) -> glib::ffi::gboolean;
    fn poppler_page_find_text_with_options(page: Ptr, text: *const c_char, options: c_uint) -> *mut glib::ffi::GList;
    fn poppler_page_get_link_mapping(page: Ptr) -> *mut glib::ffi::GList;
    fn poppler_page_free_link_mapping(list: *mut glib::ffi::GList);
    fn poppler_page_get_annot_mapping(page: Ptr) -> *mut glib::ffi::GList;
    fn poppler_page_free_annot_mapping(list: *mut glib::ffi::GList);
    fn poppler_page_get_form_field_mapping(page: Ptr) -> *mut glib::ffi::GList;
    fn poppler_page_free_form_field_mapping(list: *mut glib::ffi::GList);
    fn poppler_rectangle_free(r: *mut PRect);
    fn poppler_index_iter_new(doc: Ptr) -> Ptr;
    fn poppler_index_iter_free(iter: Ptr);
    fn poppler_index_iter_get_child(iter: Ptr) -> Ptr;
    fn poppler_index_iter_is_open(iter: Ptr) -> glib::ffi::gboolean;
    fn poppler_index_iter_get_action(iter: Ptr) -> Ptr;
    fn poppler_index_iter_next(iter: Ptr) -> glib::ffi::gboolean;
    fn poppler_action_free(a: Ptr);
    fn poppler_dest_free(d: *mut PDest);
    fn poppler_annot_get_annot_type(a: Ptr) -> c_int;
    fn poppler_annot_get_contents(a: Ptr) -> *mut c_char;
    fn poppler_annot_markup_get_label(a: Ptr) -> *mut c_char;
    fn poppler_form_field_get_field_type(f: Ptr) -> c_int;
    fn poppler_form_field_get_id(f: Ptr) -> c_int;
    fn poppler_form_field_is_read_only(f: Ptr) -> glib::ffi::gboolean;
    fn poppler_form_field_get_name(f: Ptr) -> *mut c_char;
    fn poppler_form_field_get_alternate_ui_name(f: Ptr) -> *mut c_char;
    fn poppler_form_field_button_get_button_type(f: Ptr) -> c_int;
    fn poppler_form_field_button_get_state(f: Ptr) -> glib::ffi::gboolean;
    fn poppler_form_field_button_set_state(f: Ptr, state: glib::ffi::gboolean);
    fn poppler_form_field_text_get_text_type(f: Ptr) -> c_int;
    fn poppler_form_field_text_get_text(f: Ptr) -> *mut c_char;
    fn poppler_form_field_text_set_text(f: Ptr, text: *const c_char);
    fn poppler_form_field_text_get_max_len(f: Ptr) -> c_int;
    fn poppler_form_field_text_is_password(f: Ptr) -> glib::ffi::gboolean;
    fn poppler_form_field_choice_get_choice_type(f: Ptr) -> c_int;
    fn poppler_form_field_choice_is_editable(f: Ptr) -> glib::ffi::gboolean;
    fn poppler_form_field_choice_can_select_multiple(f: Ptr) -> glib::ffi::gboolean;
    fn poppler_form_field_choice_get_n_items(f: Ptr) -> c_int;
    fn poppler_form_field_choice_get_item(f: Ptr, i: c_int) -> *mut c_char;
    fn poppler_form_field_choice_is_item_selected(f: Ptr, i: c_int) -> glib::ffi::gboolean;
    fn poppler_form_field_choice_select_item(f: Ptr, i: c_int);
    fn poppler_form_field_choice_unselect_all(f: Ptr);
    fn poppler_form_field_choice_toggle_item(f: Ptr, i: c_int);
    fn poppler_form_field_choice_set_text(f: Ptr, text: *const c_char);
    fn poppler_form_field_choice_get_text(f: Ptr) -> *mut c_char;
    fn poppler_error_quark() -> glib::ffi::GQuark;
}

fn unref(p: Ptr) {
    if !p.is_null() {
        unsafe { glib::gobject_ffi::g_object_unref(p as *mut _) };
    }
}

/// A string poppler hands over (and we free).
fn owned(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string();
    unsafe { glib::ffi::g_free(p as *mut _) };
    Some(s)
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Where the document comes from: a local file, read as needed.
#[derive(Clone)]
pub enum Src {
    File(PathBuf),
}

/// One copy of an open document.
pub struct Doc(Ptr);
// A copy is only ever used by the thread that owns it.
unsafe impl Send for Doc {}
impl Drop for Doc {
    fn drop(&mut self) {
        unref(self.0);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenError {
    /// Needs a password (or the one given was wrong).
    Password,
    Other(String),
}

/// poppler keeps its global state while any document is open, and frees it when the last one
/// goes; documents let go on several threads at once (or while the app exits) can then free it
/// twice. One tiny document is kept open for the life of the process, so that never happens.
fn keep_poppler_alive() {
    static ANCHOR: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    ANCHOR.get_or_init(|| {
        const TINY: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj 3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 10 10]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";
        let b = glib::Bytes::from_static(TINY);
        let mut err: *mut glib::ffi::GError = std::ptr::null_mut();
        let d = unsafe { poppler_document_new_from_bytes(b.to_glib_none().0, std::ptr::null(), &mut err) };
        if !err.is_null() {
            unsafe { glib::ffi::g_error_free(err) };
        }
        // Never let go (and the bytes with it).
        std::mem::forget(b);
        d as usize
    });
}

pub fn open(src: &Src, password: Option<&str>) -> Result<Doc, OpenError> {
    keep_poppler_alive();
    let pw = password.map(cstr);
    let pwp = pw.as_ref().map(|p| p.as_ptr()).unwrap_or(std::ptr::null());
    let mut err: *mut glib::ffi::GError = std::ptr::null_mut();
    let d = match src {
        Src::File(p) => {
            let uri = glib::filename_to_uri(p, None).map_err(|e| OpenError::Other(e.message().to_string()))?;
            let uri = cstr(uri.as_str());
            unsafe { poppler_document_new_from_file(uri.as_ptr(), pwp, &mut err) }
        }
    };
    if d.is_null() {
        let e: Option<glib::Error> = if err.is_null() { None } else { Some(unsafe { from_glib_full(err) }) };
        let encrypted = e.as_ref().is_some_and(|e| {
            let raw = unsafe { &*(e.as_ptr() as *const glib::ffi::GError) };
            raw.domain == unsafe { poppler_error_quark() } && raw.code == ERROR_ENCRYPTED
        });
        return Err(if encrypted { OpenError::Password } else { OpenError::Other(e.map(|e| e.message().to_string()).unwrap_or_default()) });
    }
    if !err.is_null() {
        unsafe { glib::ffi::g_error_free(err) };
    }
    Ok(Doc(d))
}

/// A page of a copy, let go when dropped.
struct Page(Ptr);
impl Drop for Page {
    fn drop(&mut self) {
        unref(self.0);
    }
}

impl Doc {
    pub fn pages(&self) -> usize {
        unsafe { poppler_document_get_n_pages(self.0) }.max(0) as usize
    }
    fn page(&self, i: usize) -> Option<Page> {
        let p = unsafe { poppler_document_get_page(self.0, i as c_int) };
        if p.is_null() { None } else { Some(Page(p)) }
    }
    pub fn size(&self, i: usize) -> (f64, f64) {
        self.page(i).map(|p| page_size(&p)).unwrap_or((612.0, 792.0))
    }
    pub fn sizes(&self) -> Vec<(f64, f64)> {
        (0..self.pages()).map(|i| self.size(i)).collect()
    }
    /// Page labels ("iv", "A-3"); None when every label is just its number.
    pub fn labels(&self) -> Option<Vec<String>> {
        let v: Vec<String> = (0..self.pages()).map(|i| self.page(i).and_then(|p| owned(unsafe { poppler_page_get_label(p.0) })).unwrap_or_else(|| (i + 1).to_string())).collect();
        if v.iter().enumerate().all(|(i, l)| *l == (i + 1).to_string()) { None } else { Some(v) }
    }
    /// Draws page [i] for printing (form fields as filled in, no screen-only annotations).
    pub fn print_page(&self, i: usize, cr: &gtk::cairo::Context) {
        if let Some(p) = self.page(i) {
            unsafe { poppler_page_render_for_printing(p.0, cr.to_raw_none()) };
        }
    }
}

fn page_size(p: &Page) -> (f64, f64) {
    let (mut w, mut h) = (0.0, 0.0);
    unsafe { poppler_page_get_size(p.0, &mut w, &mut h) };
    (w.max(1.0), h.max(1.0))
}

/// The render workers' side.
pub struct Renderer {
    doc: Doc,
    sizes: Arc<Vec<(f64, f64)>>,
    /// The last few pages used (a page keeps what it parsed).
    pages: Vec<(usize, Page)>,
}
unsafe impl Send for Renderer {}

impl Renderer {
    pub fn new(doc: Doc, sizes: Arc<Vec<(f64, f64)>>) -> Renderer {
        Renderer { doc, sizes, pages: vec![] }
    }
}

impl Backend for Renderer {
    fn render(&mut self, key: JobKey) -> Option<Pixels> {
        let i = key.page();
        let size = *self.sizes.get(i)?;
        let pos = self.pages.iter().position(|(n, _)| *n == i);
        let page = match pos {
            Some(p) => self.pages.remove(p),
            None => (i, self.doc.page(i)?),
        };
        let out = pool::draw_job(key, size, |cr| unsafe { poppler_page_render(page.1.0, cr.to_raw_none()) });
        self.pages.push(page);
        if self.pages.len() > 4 {
            self.pages.remove(0);
        }
        out
    }
    fn control(&mut self, c: &Control) {
        let Control::Form(change) = c;
        apply_form(&self.doc, change);
        self.pages.clear();
    }
}

// ---------- What the info worker answers ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub area: Rect,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub page: usize,
    pub area: Rect,
    /// Text, Highlight, FreeText, ... (the annotation type's name).
    pub kind: &'static str,
    pub author: String,
    pub contents: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Text { value: String, multiline: bool, password: bool, max_len: i32 },
    Check(bool),
    Radio(bool),
    Push,
    Choice { items: Vec<String>, selected: Vec<usize>, combo: bool, editable: bool, multiple: bool, text: String },
    Signature,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub id: i32,
    pub area: Rect,
    pub kind: FieldKind,
    pub read_only: bool,
    pub name: String,
    /// The field's own description (its tooltip), else its name.
    pub label: String,
}

/// What's on a page besides its picture.
#[derive(Clone, Debug, Default)]
pub struct PageInfo {
    pub links: Vec<Link>,
    pub notes: Vec<Note>,
    pub fields: Vec<Field>,
}

/// A page's text with one rectangle per character (for selecting and copying).
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub chars: Vec<char>,
    pub rects: Vec<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    pub depth: usize,
    pub target: Target,
    pub has_children: bool,
    pub open: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Props {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub version: Option<String>,
    pub linearized: bool,
    pub permissions: u32,
    pub attachments: u32,
    pub fields: usize,
}

#[derive(Clone, Debug)]
pub enum FormChange {
    Text(i32, String),
    Button(i32, bool),
    Choice(i32, Vec<usize>),
    ChoiceText(i32, String),
}

impl FormChange {
    pub fn id(&self) -> i32 {
        match self {
            FormChange::Text(i, _) | FormChange::Button(i, _) | FormChange::Choice(i, _) | FormChange::ChoiceText(i, _) => *i,
        }
    }
}

pub fn apply_form(doc: &Doc, change: &FormChange) {
    let f = unsafe { poppler_document_get_form_field(doc.0, change.id()) };
    if f.is_null() {
        return;
    }
    unsafe {
        match change {
            FormChange::Text(_, t) => poppler_form_field_text_set_text(f, cstr(t).as_ptr()),
            FormChange::Button(_, on) => poppler_form_field_button_set_state(f, *on as glib::ffi::gboolean),
            FormChange::Choice(_, sel) => {
                poppler_form_field_choice_unselect_all(f);
                for (k, i) in sel.iter().enumerate() {
                    if k == 0 {
                        poppler_form_field_choice_select_item(f, *i as c_int);
                    } else {
                        poppler_form_field_choice_toggle_item(f, *i as c_int);
                    }
                }
            }
            FormChange::ChoiceText(_, t) => poppler_form_field_choice_set_text(f, cstr(t).as_ptr()),
        }
    }
    unref(f);
}

/// PDF coordinates (from the bottom) to ours (from the top).
fn flip(r: &PRect, h: f64) -> Rect {
    Rect { x1: r.x1.min(r.x2), y1: h - r.y1.max(r.y2), x2: r.x1.max(r.x2), y2: h - r.y1.min(r.y2) }
}

fn each(list: *mut glib::ffi::GList, mut f: impl FnMut(Ptr)) {
    let mut l = list;
    while !l.is_null() {
        let node = unsafe { &*l };
        f(node.data as Ptr);
        l = node.next;
    }
}

fn dest_target(doc: &Doc, d: *mut PDest) -> Target {
    if d.is_null() {
        return Target::None;
    }
    let d = unsafe { &*d };
    if d.ty == DEST_NAMED {
        return unsafe { d.named_dest.as_ref() }.map(|p| Target::Named(unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string())).unwrap_or(Target::None);
    }
    if d.page_num < 1 {
        return Target::None;
    }
    let page = (d.page_num - 1) as usize;
    let h = doc.size(page).1;
    let change_left = d.bits & 1 != 0;
    let change_top = d.bits & 2 != 0;
    let (top, left) = match d.ty {
        DEST_XYZ => (change_top.then(|| h - d.top), change_left.then_some(d.left)),
        DEST_FITH | DEST_FITBH => (change_top.then(|| h - d.top), None),
        DEST_FITR => (Some(h - d.top.max(d.bottom)), Some(d.left)),
        _ => (None, None),
    };
    Target::Page { page, top: top.map(|t| t.clamp(0.0, h)), left }
}

fn action_target(doc: &Doc, a: Ptr) -> Target {
    if a.is_null() {
        return Target::None;
    }
    let any = unsafe { &*(a as *const PActionAny) };
    let s = |p: *mut c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string() };
    match any.ty {
        ACTION_GOTO_DEST => dest_target(doc, unsafe { &*(a as *const PActionGoto) }.dest),
        ACTION_GOTO_REMOTE => Target::Remote(s(unsafe { &*(a as *const PActionRemote) }.file_name)),
        ACTION_LAUNCH => Target::Launch(s(unsafe { &*(a as *const PActionRemote) }.file_name)),
        ACTION_URI => Target::Uri(s(unsafe { &*(a as *const PActionUri) }.uri)),
        ACTION_NAMED => Target::Action(s(unsafe { &*(a as *const PActionUri) }.uri)),
        ACTION_JAVASCRIPT => Target::Script,
        _ => Target::None,
    }
}

fn annot_kind(t: c_int) -> &'static str {
    match t {
        1 => "Text",
        3 => "FreeText",
        4 => "Line",
        5 => "Square",
        6 => "Circle",
        7 => "Polygon",
        8 => "PolyLine",
        9 => "Highlight",
        10 => "Underline",
        11 => "Squiggly",
        12 => "StrikeOut",
        13 => "Stamp",
        14 => "Caret",
        15 => "Ink",
        17 => "FileAttachment",
        18 => "Sound",
        _ => "",
    }
}

fn field_info(f: Ptr, area: Rect) -> Field {
    unsafe {
        let kind = match poppler_form_field_get_field_type(f) {
            1 => match poppler_form_field_button_get_button_type(f) {
                1 => FieldKind::Check(poppler_form_field_button_get_state(f) != 0),
                2 => FieldKind::Radio(poppler_form_field_button_get_state(f) != 0),
                _ => FieldKind::Push,
            },
            2 => FieldKind::Text {
                value: owned(poppler_form_field_text_get_text(f)).unwrap_or_default(),
                multiline: poppler_form_field_text_get_text_type(f) == 1,
                password: poppler_form_field_text_is_password(f) != 0,
                max_len: poppler_form_field_text_get_max_len(f),
            },
            3 => {
                let n = poppler_form_field_choice_get_n_items(f).max(0);
                FieldKind::Choice {
                    items: (0..n).map(|i| owned(poppler_form_field_choice_get_item(f, i)).unwrap_or_default()).collect(),
                    selected: (0..n).filter(|i| poppler_form_field_choice_is_item_selected(f, *i) != 0).map(|i| i as usize).collect(),
                    combo: poppler_form_field_choice_get_choice_type(f) == 0,
                    editable: poppler_form_field_choice_is_editable(f) != 0,
                    multiple: poppler_form_field_choice_can_select_multiple(f) != 0,
                    text: owned(poppler_form_field_choice_get_text(f)).unwrap_or_default(),
                }
            }
            4 => FieldKind::Signature,
            _ => FieldKind::Unknown,
        };
        let name = owned(poppler_form_field_get_name(f)).unwrap_or_default();
        let label = owned(poppler_form_field_get_alternate_ui_name(f)).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| name.clone());
        Field { id: poppler_form_field_get_id(f), area, kind, read_only: poppler_form_field_is_read_only(f) != 0, name, label }
    }
}

fn page_info(doc: &Doc, i: usize) -> PageInfo {
    let Some(p) = doc.page(i) else { return PageInfo::default() };
    let h = page_size(&p).1;
    let mut info = PageInfo::default();
    unsafe {
        let list = poppler_page_get_link_mapping(p.0);
        each(list, |m| {
            let m = &*(m as *const PMapping);
            info.links.push(Link { area: flip(&m.area, h), target: action_target(doc, m.ptr) });
        });
        poppler_page_free_link_mapping(list);
        let list = poppler_page_get_annot_mapping(p.0);
        each(list, |m| {
            let m = &*(m as *const PMapping);
            let t = poppler_annot_get_annot_type(m.ptr);
            let kind = annot_kind(t);
            if kind.is_empty() {
                return;
            }
            let contents = owned(poppler_annot_get_contents(m.ptr)).unwrap_or_default();
            if contents.trim().is_empty() {
                return;
            }
            let author = owned(poppler_annot_markup_get_label(m.ptr)).unwrap_or_default();
            info.notes.push(Note { page: i, area: flip(&m.area, h), kind, author, contents });
        });
        poppler_page_free_annot_mapping(list);
        let list = poppler_page_get_form_field_mapping(p.0);
        each(list, |m| {
            let m = &*(m as *const PMapping);
            info.fields.push(field_info(m.ptr, flip(&m.area, h)));
        });
        poppler_page_free_form_field_mapping(list);
    }
    info
}

fn page_text(doc: &Doc, i: usize) -> PageText {
    let Some(p) = doc.page(i) else { return PageText::default() };
    let text = owned(unsafe { poppler_page_get_text(p.0) }).unwrap_or_default();
    let mut rects: *mut PRect = std::ptr::null_mut();
    let mut n: c_uint = 0;
    let ok = unsafe { poppler_page_get_text_layout(p.0, &mut rects, &mut n) } != 0;
    let mut out = PageText::default();
    if ok && !rects.is_null() {
        let rs = unsafe { std::slice::from_raw_parts(rects, n as usize) };
        for (c, r) in text.chars().zip(rs.iter()) {
            out.chars.push(c);
            out.rects.push(Rect { x1: r.x1, y1: r.y1, x2: r.x2, y2: r.y2 });
        }
        unsafe { glib::ffi::g_free(rects as *mut _) };
    }
    out
}

fn find(doc: &Doc, i: usize, q: &CString, flags: u32) -> Vec<Rect> {
    let Some(p) = doc.page(i) else { return vec![] };
    let h = page_size(&p).1;
    let mut out = vec![];
    unsafe {
        let list = poppler_page_find_text_with_options(p.0, q.as_ptr(), flags);
        each(list, |r| {
            out.push(flip(&*(r as *const PRect), h));
            poppler_rectangle_free(r as *mut PRect);
        });
        glib::ffi::g_list_free(list);
    }
    out
}

fn outline(doc: &Doc) -> Vec<OutlineItem> {
    fn walk(doc: &Doc, it: Ptr, depth: usize, out: &mut Vec<OutlineItem>) {
        if depth > 32 || out.len() > 20_000 {
            return;
        }
        loop {
            unsafe {
                let a = poppler_index_iter_get_action(it);
                let title = if a.is_null() { String::new() } else { (&*(a as *const PActionAny)).title.as_ref().map(|t| CStr::from_ptr(t).to_string_lossy().to_string()).unwrap_or_default() };
                let target = action_target(doc, a);
                if !a.is_null() {
                    poppler_action_free(a);
                }
                let child = poppler_index_iter_get_child(it);
                out.push(OutlineItem { title: title.split_whitespace().collect::<Vec<_>>().join(" "), depth, target, has_children: !child.is_null(), open: poppler_index_iter_is_open(it) != 0 });
                if !child.is_null() {
                    walk(doc, child, depth + 1, out);
                    poppler_index_iter_free(child);
                }
                if poppler_index_iter_next(it) == 0 {
                    break;
                }
            }
        }
    }
    let mut out = vec![];
    let it = unsafe { poppler_index_iter_new(doc.0) };
    if !it.is_null() {
        walk(doc, it, 0, &mut out);
        unsafe { poppler_index_iter_free(it) };
    }
    out
}

fn date(d: *mut glib::ffi::GDateTime) -> Option<i64> {
    if d.is_null() {
        return None;
    }
    let dt: glib::DateTime = unsafe { from_glib_full(d) };
    Some(dt.to_unix())
}

fn props(doc: &Doc) -> Props {
    let s = |p: *mut c_char| owned(p).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    unsafe {
        Props {
            title: s(poppler_document_get_title(doc.0)),
            author: s(poppler_document_get_author(doc.0)),
            subject: s(poppler_document_get_subject(doc.0)),
            keywords: s(poppler_document_get_keywords(doc.0)),
            creator: s(poppler_document_get_creator(doc.0)),
            producer: s(poppler_document_get_producer(doc.0)),
            created: date(poppler_document_get_creation_date_time(doc.0)),
            modified: date(poppler_document_get_modification_date_time(doc.0)),
            version: s(poppler_document_get_pdf_version_string(doc.0)),
            linearized: poppler_document_is_linearized(doc.0) != 0,
            permissions: poppler_document_get_permissions(doc.0),
            attachments: poppler_document_get_n_attachments(doc.0),
            fields: 0,
        }
    }
}

/// Whether a document of this size can be held in memory once more: half of what is free, at most.
fn room(size: u64, meminfo: &str) -> bool {
    let free = meminfo.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    free.is_none_or(|kb| size <= kb * 512)
}

/// Saves a copy, with what was filled in, to the file the user chose (`source`, the document's own, too).
fn save(doc: &Doc, password: Option<&str>, source: &Path, chosen: &Path) -> Result<(), String> {
    use std::io::Seek;
    use std::os::fd::FromRawFd;
    // In memory first: poppler reads from the document meanwhile, and doesn't notice a full disk.
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    if !room(size, &std::fs::read_to_string("/proc/meminfo").unwrap_or_default()) {
        return Err(std::io::Error::from_raw_os_error(libc::ENOMEM).to_string());
    }
    let fd = unsafe { libc::memfd_create(c"docctrl-copy".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut made = unsafe { std::fs::File::from_raw_fd(fd) };
    // (By this name: poppler_document_save_to_fd leaves the last part of the file unwritten.)
    let uri = cstr(&format!("file:///proc/self/fd/{fd}"));
    let mut err: *mut glib::ffi::GError = std::ptr::null_mut();
    let ok = unsafe { poppler_document_save(doc.0, uri.as_ptr(), &mut err) } != 0;
    if !err.is_null() {
        let e: glib::Error = unsafe { from_glib_full(err) };
        return Err(e.message().to_string());
    }
    if !ok {
        return Err(String::new());
    }
    made.rewind().map_err(|e| e.to_string())?;
    let pages = doc.pages();
    crate::data::save_copy::write(source, chosen, &mut made, &|p| match open(&Src::File(p.to_path_buf()), password) {
        Ok(d) if d.pages() == pages => Ok(()),
        Err(OpenError::Other(e)) => Err(e),
        _ => Err(String::new()),
    })
}

// ---------- The info worker ----------

pub enum SearchMsg {
    /// Matches on a page (only pages with matches are sent).
    Hits(usize, Vec<Rect>),
    /// Pages searched so far, of all.
    Progress(usize),
    Done,
}

enum Req {
    PageInfo(usize, async_channel::Sender<PageInfo>),
    Text(usize, async_channel::Sender<PageText>),
    Search { query: String, flags: u32, start: usize, generation: u64, out: async_channel::Sender<SearchMsg> },
    Outline(async_channel::Sender<Vec<OutlineItem>>),
    Props(async_channel::Sender<Props>),
    Notes(async_channel::Sender<Vec<Note>>),
    FindDest(String, async_channel::Sender<Target>),
    Form(FormChange, async_channel::Sender<()>),
    Save { source: PathBuf, chosen: PathBuf, reply: async_channel::Sender<Result<(), String>> },
}

struct Search {
    query: CString,
    flags: u32,
    next: usize,
    left: usize,
    generation: u64,
    out: async_channel::Sender<SearchMsg>,
}

/// The info worker's handle (main thread side).
#[derive(Clone)]
pub struct Info {
    tx: std::sync::mpsc::Sender<Req>,
    search_gen: Arc<AtomicU64>,
}

impl Info {
    fn spawn(doc: Doc, password: Option<String>) -> Info {
        let (tx, rx) = std::sync::mpsc::channel::<Req>();
        let generation = Arc::new(AtomicU64::new(0));
        let g2 = generation.clone();
        std::thread::Builder::new()
            .name("docctrl-info".into())
            .spawn(move || {
                let n = doc.pages();
                let mut search: Option<Search> = None;
                let mut fields_count: Option<usize> = None;
                loop {
                    let req = if search.is_some() {
                        match rx.try_recv() {
                            Ok(r) => Some(r),
                            Err(std::sync::mpsc::TryRecvError::Empty) => None,
                            Err(_) => return,
                        }
                    } else {
                        match rx.recv() {
                            Ok(r) => Some(r),
                            Err(_) => return,
                        }
                    };
                    match req {
                        Some(Req::PageInfo(i, r)) => {
                            let _ = r.send_blocking(page_info(&doc, i));
                        }
                        Some(Req::Text(i, r)) => {
                            let _ = r.send_blocking(page_text(&doc, i));
                        }
                        Some(Req::Search { query, flags, start, generation, out }) => {
                            search = (!query.is_empty() && n > 0).then(|| Search { query: cstr(&query), flags, next: start.min(n - 1), left: n, generation, out });
                        }
                        Some(Req::Outline(r)) => {
                            let _ = r.send_blocking(outline(&doc));
                        }
                        Some(Req::Props(r)) => {
                            let mut p = props(&doc);
                            let c = *fields_count.get_or_insert_with(|| (0..n).map(|i| page_info(&doc, i).fields.len()).sum());
                            p.fields = c;
                            let _ = r.send_blocking(p);
                        }
                        Some(Req::Notes(r)) => {
                            let _ = r.send_blocking((0..n).flat_map(|i| page_info(&doc, i).notes).collect());
                        }
                        Some(Req::FindDest(name, r)) => {
                            let c = cstr(&name);
                            let d = unsafe { poppler_document_find_dest(doc.0, c.as_ptr()) };
                            let t = dest_target(&doc, d);
                            if !d.is_null() {
                                unsafe { poppler_dest_free(d) };
                            }
                            let _ = r.send_blocking(if matches!(t, Target::Named(_)) { Target::None } else { t });
                        }
                        Some(Req::Form(c, r)) => {
                            apply_form(&doc, &c);
                            let _ = r.send_blocking(());
                        }
                        Some(Req::Save { source, chosen, reply }) => {
                            let _ = reply.send_blocking(save(&doc, password.as_deref(), &source, &chosen));
                        }
                        None => {}
                    }
                    // One page of the search at a time, so other questions are answered in between.
                    if let Some(s) = search.as_mut() {
                        if g2.load(Ordering::SeqCst) != s.generation {
                            search = None;
                            continue;
                        }
                        let i = s.next;
                        let hits = find(&doc, i, &s.query, s.flags);
                        if !hits.is_empty() {
                            let _ = s.out.send_blocking(SearchMsg::Hits(i, hits));
                        }
                        s.left -= 1;
                        s.next = (i + 1) % n;
                        let _ = s.out.send_blocking(SearchMsg::Progress(n - s.left));
                        if s.left == 0 {
                            let _ = s.out.send_blocking(SearchMsg::Done);
                            search = None;
                        }
                    }
                }
            })
            .expect("info thread");
        Info { tx, search_gen: generation }
    }

    async fn ask<T>(&self, make: impl FnOnce(async_channel::Sender<T>) -> Req) -> Option<T> {
        let (tx, rx) = async_channel::bounded(1);
        self.tx.send(make(tx)).ok()?;
        rx.recv().await.ok()
    }

    pub async fn page_info(&self, i: usize) -> Option<PageInfo> {
        self.ask(|r| Req::PageInfo(i, r)).await
    }
    pub async fn text(&self, i: usize) -> Option<PageText> {
        self.ask(|r| Req::Text(i, r)).await
    }
    pub async fn outline(&self) -> Vec<OutlineItem> {
        self.ask(Req::Outline).await.unwrap_or_default()
    }
    pub async fn props(&self) -> Option<Props> {
        self.ask(Req::Props).await
    }
    pub async fn notes(&self) -> Vec<Note> {
        self.ask(Req::Notes).await.unwrap_or_default()
    }
    pub async fn find_dest(&self, name: &str) -> Target {
        let n = name.to_string();
        self.ask(|r| Req::FindDest(n, r)).await.unwrap_or(Target::None)
    }
    pub async fn form(&self, c: FormChange) {
        self.ask(|r| Req::Form(c, r)).await;
    }
    /// `source` is the document's own file.
    pub async fn save(&self, source: PathBuf, chosen: PathBuf) -> Result<(), String> {
        self.ask(|reply| Req::Save { source, chosen, reply }).await.unwrap_or(Err(String::new()))
    }
    /// Starts a search from page [start] round to the page before it; an earlier one stops.
    pub fn search(&self, query: &str, flags: u32, start: usize) -> async_channel::Receiver<SearchMsg> {
        let generation = self.search_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let (out, rx) = async_channel::unbounded();
        let _ = self.tx.send(Req::Search { query: query.to_string(), flags, start, generation, out });
        rx
    }
    pub fn stop_search(&self) {
        self.search_gen.fetch_add(1, Ordering::SeqCst);
    }
}

/// An opened PDF: its pages, the render workers' copies and the info worker.
pub struct Opened {
    pub sizes: Vec<(f64, f64)>,
    pub labels: Option<Vec<String>>,
    pub renderers: Vec<Box<dyn Backend>>,
    pub info: Info,
    /// For printing (used on the main thread only).
    pub print: Doc,
}

/// Opens [src] (on a worker thread): [workers] copies for drawing, one for the info worker, one
/// for printing.
pub fn open_all(src: &Src, password: Option<&str>, workers: usize) -> Result<Opened, OpenError> {
    let first = open(src, password)?;
    let sizes = first.sizes();
    let labels = first.labels();
    let shared = Arc::new(sizes.clone());
    let mut renderers: Vec<Box<dyn Backend>> = vec![];
    for _ in 0..workers.max(1) {
        renderers.push(Box::new(Renderer::new(open(src, password)?, shared.clone())));
    }
    let print = open(src, password)?;
    Ok(Opened { sizes, labels, renderers, info: Info::spawn(first, password.map(|p| p.to_string())), print })
}



#[cfg(test)]
mod tests {
    use super::*;

    /// The synthetic documents (scripts/make-test-docs.py) in DOCCTRL_TEST_DOCS.
    fn docs() -> Option<PathBuf> {
        hook_os!("DOCCTRL_TEST_DOCS").map(PathBuf::from)
    }

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        gtk::glib::MainContext::new().block_on(f)
    }

    #[test]
    fn multipage_outline_links_notes_text_search() {
        let Some(d) = docs() else { return };
        let o = open_all(&Src::File(d.join("multipage.pdf")), None, 1).expect("opens");
        assert_eq!(o.sizes.len(), 12);
        assert_eq!(o.labels.as_ref().map(|l| l[0].as_str()), Some("i"));
        let ol = block(o.info.outline());
        assert_eq!(ol.len(), 12);
        assert_eq!(ol[0].title, "Chapter 1");
        assert_eq!(ol[1].depth, 1);
        assert!(matches!(ol[2].target, Target::Page { page: 2, .. }));
        let pi = block(o.info.page_info(0)).unwrap();
        let kinds: Vec<&Target> = pi.links.iter().map(|l| &l.target).collect();
        assert!(kinds.iter().any(|t| matches!(t, Target::Page { page: 5, .. })), "{kinds:?}");
        assert!(kinds.iter().any(|t| matches!(t, Target::Uri(u) if u == "https://example.org/docctrl-test")));
        assert!(kinds.iter().any(|t| matches!(t, Target::Script)));
        assert!(kinds.iter().any(|t| matches!(t, Target::Launch(_))));
        // Links are in our coordinates (from the top): on the page's lower half.
        assert!(pi.links.iter().all(|l| l.area.y1 > 300.0 && l.area.y1 < l.area.y2));
        assert_eq!(pi.notes.len(), 2);
        assert!(pi.notes.iter().any(|n| n.kind == "Text" && n.author == "Alex" && n.contents.contains("test comment")));
        let tx = block(o.info.text(0)).unwrap();
        assert_eq!(tx.chars.len(), tx.rects.len());
        assert!(tx.chars.iter().collect::<String>().starts_with("Chapter 1"));
        // The title's rectangle is near the top.
        assert!(tx.rects[0].y1 < 70.0);
        let rx = o.info.search("part two", FIND_IGNORE_DIACRITICS, 0);
        let mut pages = vec![];
        while let Ok(m) = rx.recv_blocking() {
            match m {
                SearchMsg::Hits(p, r) => {
                    assert!(r[0].y1 < 70.0, "{r:?}");
                    pages.push(p)
                }
                SearchMsg::Done => break,
                _ => {}
            }
        }
        assert_eq!(pages, vec![1, 3, 5, 7, 9, 11]);
        let p = block(o.info.props()).unwrap();
        assert_eq!(p.title.as_deref(), Some("DocCtrl test document"));
        assert_eq!(p.author.as_deref(), Some("Alex Example"));
        assert!(p.created.is_some());
    }

    #[test]
    fn passwords() {
        let Some(d) = docs() else { return };
        let src = Src::File(d.join("encrypted.pdf"));
        assert!(matches!(open(&src, None), Err(OpenError::Password)));
        assert!(matches!(open(&src, Some("wrong")), Err(OpenError::Password)));
        let doc = open(&src, Some("secret")).expect("right password");
        assert_eq!(doc.pages(), 3);
        assert!(page_text(&doc, 0).chars.iter().collect::<String>().contains("Protected page 1"));
    }

    #[test]
    fn too_large_for_memory_is_known_before() {
        let info = "MemTotal:        7000000 kB\nMemFree:          100000 kB\nMemAvailable:    2000000 kB\n";
        assert!(room(1_000_000 * 1024, info));
        assert!(!room(1_000_001 * 1024, info));
        assert!(room(u64::MAX, ""), "not known: tried");
    }

    #[test]
    fn forms_fill_and_save() {
        let Some(d) = docs() else { return };
        let o = open_all(&Src::File(d.join("form.pdf")), None, 1).expect("opens");
        let pi = block(o.info.page_info(0)).unwrap();
        let by = |n: &str| pi.fields.iter().find(|f| f.name == n).cloned().unwrap_or_else(|| panic!("{n}: {:?}", pi.fields));
        let name = by("name");
        assert!(matches!(&name.kind, FieldKind::Text { value, .. } if value == "Alex"));
        assert_eq!(name.label, "Your name");
        assert!(matches!(by("notes").kind, FieldKind::Text { multiline: true, .. }));
        assert!(matches!(by("agree").kind, FieldKind::Check(false)));
        assert!(matches!(&by("colour").kind, FieldKind::Choice { items, selected, combo: true, .. } if items.len() == 3 && selected == &vec![1]));
        assert_eq!(pi.fields.iter().filter(|f| matches!(f.kind, FieldKind::Radio(_))).count(), 2);
        block(o.info.form(FormChange::Text(name.id, "Sam".into())));
        block(o.info.form(FormChange::Button(by("agree").id, true)));
        block(o.info.form(FormChange::Choice(by("colour").id, vec![2])));
        let out = std::env::temp_dir().join(format!("docctrl-form-{}.pdf", std::process::id()));
        block(o.info.save(d.join("form.pdf"), out.clone())).expect("saves");
        let o2 = open_all(&Src::File(out.clone()), None, 1).expect("reopens");
        let pi = block(o2.info.page_info(0)).unwrap();
        let by = |n: &str| pi.fields.iter().find(|f| f.name == n).cloned().unwrap();
        assert!(matches!(&by("name").kind, FieldKind::Text { value, .. } if value == "Sam"));
        assert!(matches!(by("agree").kind, FieldKind::Check(true)));
        assert!(matches!(&by("colour").kind, FieldKind::Choice { selected, .. } if selected == &vec![2]));
        // Over the document itself while it is open: it holds the change, and the open one goes on.
        block(o2.info.form(FormChange::Text(by("name").id, "Kim".into())));
        block(o2.info.save(out.clone(), out.clone())).expect("saves over itself");
        assert!(block(o2.info.page_info(0)).is_some());
        block(o2.info.save(out.clone(), out.clone())).expect("and once more");
        let o3 = open_all(&Src::File(out.clone()), None, 1).expect("reopens");
        let pi = block(o3.info.page_info(0)).unwrap();
        assert!(pi.fields.iter().any(|f| matches!(&f.kind, FieldKind::Text { value, .. } if value == "Kim")));
        std::fs::remove_file(out).ok();
        // One with a password keeps it.
        let out = std::env::temp_dir().join(format!("docctrl-locked-{}.pdf", std::process::id()));
        std::fs::copy(d.join("encrypted.pdf"), &out).unwrap();
        let o = open_all(&Src::File(out.clone()), Some("secret"), 1).expect("opens");
        block(o.info.save(out.clone(), out.clone())).expect("saves over itself");
        assert!(matches!(open(&Src::File(out.clone()), None), Err(OpenError::Password)));
        assert_eq!(open(&Src::File(out.clone()), Some("secret")).unwrap().pages(), 3);
        std::fs::remove_file(out).ok();
    }

    /// Several render workers drawing the same document at once, many times (poppler copies on
    /// threads of their own must not get in each other's way).
    #[test]
    fn workers_in_parallel() {
        let Some(d) = docs() else { return };
        // embedded.pdf: large.pdf through pdftocairo -pdf (embedded TrueType fonts), when made.
        for name in ["multipage.pdf", "large.pdf", "form.pdf", "embedded.pdf"] {
            if !d.join(name).exists() {
                continue;
            }
            let o = open_all(&Src::File(d.join(name)), None, 4).expect("opens");
            let n = o.sizes.len();
            let (pool, rx) = pool::Pool::new(o.renderers);
            let mut jobs = vec![];
            for p in 0..n.min(60) {
                jobs.push(JobKey::Preview { page: p as u32, rot: (p % 4) as u8 });
                for t in 0..4u16 {
                    jobs.push(JobKey::Tile { page: p as u32, scale: 3000, rot: 0, tx: t % 2, ty: t / 2 });
                }
            }
            let want = jobs.len();
            pool.set_wanted(jobs);
            let mut got = 0;
            while got < want {
                let d = rx.recv_blocking().unwrap();
                let px = d.pixels.expect("drawn");
                assert!(px.width > 0 && px.data.len() >= px.stride * px.height as usize);
                got += 1;
            }
        }
    }
}

#[cfg(test)]
mod stress {
    use super::*;

    /// One render worker drawing while the info worker reads text and searches the same document
    /// (each with its own copy): what the reader does all the time.
    #[test]
    fn render_while_reading_text() {
        let Some(d) = hook_os!("DOCCTRL_TEST_DOCS").map(PathBuf::from) else { return };
        let Ok(name) = hook!("DOCCTRL_STRESS") else { return };
        let o = open_all(&Src::File(d.join(name)), None, 1).expect("opens");
        let n = o.sizes.len();
        let (pool, rx) = pool::Pool::new(o.renderers);
        let jobs: Vec<JobKey> = (0..n.min(80)).flat_map(|p| [JobKey::Preview { page: p as u32, rot: 0 }, JobKey::Tile { page: p as u32, scale: 2500, rot: 1, tx: 0, ty: 0 }]).collect();
        let want = jobs.len();
        pool.set_wanted(jobs);
        let info = o.info.clone();
        let t = std::thread::spawn(move || {
            let ctx = gtk::glib::MainContext::new();
            for p in 0..n.min(80) {
                let tx = ctx.block_on(info.text(p)).unwrap();
                assert!(!tx.chars.is_empty());
                ctx.block_on(info.page_info(p)).unwrap();
            }
            let rx = info.search("Line 7", 0, 0);
            while let Ok(m) = rx.recv_blocking() {
                if matches!(m, SearchMsg::Done) {
                    break;
                }
            }
        });
        for _ in 0..want {
            assert!(rx.recv_blocking().unwrap().pixels.is_some());
        }
        t.join().unwrap();
    }
}
