// SPDX-License-Identifier: GPL-3.0-only
// The shared Ctrl file: not every app uses all of it (set_radius, set_backdrop).
#[allow(dead_code)]
pub mod blurbar;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod actions;
pub mod docview;
pub mod epub_view;
pub mod forms;
pub mod home;
pub mod library;
pub mod lock;
pub mod outline;
pub mod pages;
pub mod print;
pub mod props;
pub mod reader;
pub mod recent;
pub mod release;
pub mod render;
pub mod settings;
#[cfg(feature = "testhooks")]
pub mod soak;
pub mod util;
pub mod widgets;
pub mod window;
pub mod you;
