//! Browser: the web on a small screen. This app is the screen, the cursor
//! and the keys; `gh0st-webd`, a C++ helper it starts, runs WebKit and
//! paints the page. They talk over a socket pair and share pictures
//! through a frame ring. The design is in docs/browser.md.

#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod address;
pub mod app;
pub mod cursor;
pub mod fake;
pub mod helper;
pub mod jail;
pub mod proto;
pub mod store;
pub mod tabs;
