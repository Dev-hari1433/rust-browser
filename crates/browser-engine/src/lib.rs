//! Web page rendering behind a small, message-based interface.
//!
//! [`EngineHandle`] is what the rest of the browser uses: it can be cloned and
//! called from any thread, never blocks, and forwards [`EngineCommand`]s to a
//! dedicated engine thread. That thread owns a [`RenderBackend`]; the only one
//! today is [`ServoBackend`].

mod backend;
mod engine_thread;
mod pages;
mod servo_backend;
mod surface;
#[cfg(target_os = "android")]
mod vsync;
mod waker;

pub use backend::{
    EditKey, EngineCommand, EngineError, EngineEvent, EngineOptions, EventSink, LoadPhase,
    RenderBackend, TouchPhase,
};
pub use engine_thread::EngineHandle;
pub use image::RgbaImage;
#[cfg(target_os = "android")]
pub use ndk::native_window::NativeWindow;
pub use servo_backend::ServoBackend;
pub use surface::SurfaceTarget;
pub use waker::EngineWaker;
