//! The YAQS backend, shared by the Tauri app (src-tauri) and the GPUI spike
//! (crates/yaqs-gpui). Nothing here knows about a UI: results leave through
//! the poller's sink.

pub mod a2s;
pub mod addr;
pub mod discover;
pub mod geo;
pub mod history;
pub mod master;
pub mod poller;
pub mod throttle;
