//! The boundary between Kotlin and Rust.
//!
//! * Calls into Rust that return nothing only queue a message, so they are safe to
//!   make from the Android UI thread. Those that return something read files or wait
//!   for servers and belong on a background thread, unless they say otherwise, and so
//!   does [`Browser::new`].
//! * Calls into Kotlin come from the `browser-core` thread, never the UI thread.
//! * UniFFI catches panics in exported functions and throws them in Kotlin as
//!   `InternalException`, so none can unwind into the JVM. The controller catches its own
//!   and goes on.

uniffi::setup_scaffolding!();

mod browser;
mod controller;
mod diagnostics;
mod downloads;
mod extras;
mod guard;
mod logging;
mod notify;
mod port;
mod prompts;
mod saved;
mod services;
mod thumbnails;
mod types;

pub use browser::Browser;
pub use extras::*;
pub use port::*;
pub use types::*;
