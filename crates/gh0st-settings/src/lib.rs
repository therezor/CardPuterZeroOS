//! Settings: an app like any other, built on the gh0st SDK. It shows Wi-Fi,
//! network, Bluetooth, display, sound, appearance, apps, system, privacy and
//! about, and goes through the root helper for what needs root. A library
//! too, so the mockups can draw its pages from made-up state.

pub mod app;
pub mod bluez;
pub mod join;
pub mod model;
pub mod nm;
pub mod setup;
pub mod wallpaper;
