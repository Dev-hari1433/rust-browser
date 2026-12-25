//! The boundary between Kotlin and Rust.
//!
//! * Calls into Rust that return nothing only queue a message, so they are safe to
//!   make from the Android UI thread. Those that return something read files or wait
//!   for servers and belong on a background thread, and so does [`Browser::new`].
//! * Calls into Kotlin come from the `browser-core` thread, never the UI thread.
//! * UniFFI catches panics in exported functions and [`guard::contain`] does the
//!   same for the hand-written JNI functions, so none can unwind into the JVM.

uniffi::setup_scaffolding!();

mod browser;
mod controller;
mod diagnostics;
mod downloads;
mod extras;
mod guard;
mod logging;
mod notify;
mod prompts;
mod saved;
mod services;
#[cfg(target_os = "android")]
mod surface_jni;
mod thumbnails;
mod types;

pub use browser::Browser;
pub use extras::record_crash;
pub use types::*;
