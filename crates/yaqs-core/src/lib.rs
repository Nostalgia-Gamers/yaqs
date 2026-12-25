//! The YAQS backend, used by the app in crates/yaqs-gpui
//! (and by the old Tauri one). Nothing here knows about a UI: results leave through
//! the poller's sink.

pub mod a2s;
pub mod addr;
pub mod discover;
pub mod geo;
pub mod history;
pub mod master;
pub mod poller;
pub mod throttle;
