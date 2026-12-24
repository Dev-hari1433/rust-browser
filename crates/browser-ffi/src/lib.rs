//! The boundary between Kotlin and Rust.
//!
//! * Calls into Rust only validate their arguments and queue a message, so they
//!   are safe to make from the Android UI thread. The one exception is
//!   [`Browser::new`], which reads files and starts threads.
//! * Calls into Kotlin come from the `browser-core` thread, never the UI thread.
//! * UniFFI catches panics in exported functions and [`guard::contain`] does the
//!   same for the hand-written JNI functions, so none can unwind into the JVM.

uniffi::setup_scaffolding!();

mod browser;
mod controller;
mod guard;
mod logging;
#[cfg(target_os = "android")]
mod surface_jni;

pub use browser::{
    Browser, BrowserError, BrowserListener, BrowserOptions, BrowserState, Key, LoadState, TabInfo,
    Touch,
};
