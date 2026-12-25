//! Web page rendering behind a small, message-based interface.
//!
//! [`EngineHandle`] is what the rest of the browser uses: it can be cloned and
//! called from any thread, never blocks, and forwards [`EngineCommand`]s to a
//! dedicated engine thread. That thread owns a [`RenderBackend`]; the only one
//! today is [`ServoBackend`].

mod accessibility;
mod backend;
mod engine_thread;
mod page;
mod pages;
mod prompts;
mod scripts;
mod servo_backend;
mod stats;
mod surface;
#[cfg(target_os = "android")]
mod vsync;
mod waker;

pub use accessibility::{AccessibilityAction, AccessibleNode, AccessibleRole};
pub use backend::{
    ConsoleLevel, EditKey, EngineCommand, EngineError, EngineEvent, EngineOptions, EventSink,
    LoadPhase, PageOptions, Position, RenderBackend, TouchPhase,
};
pub use engine_thread::EngineHandle;
pub use image::RgbaImage;
#[cfg(target_os = "android")]
pub use ndk::native_window::NativeWindow;
pub use prompts::{MenuAction, Permission, Prompt, PromptAnswer, PromptId, SelectOption};
pub use servo_backend::ServoBackend;
pub use stats::{FrameTimes, Performance};
pub use surface::SurfaceTarget;
pub use waker::EngineWaker;

/// How smoothly pages have been drawn so far.
pub fn performance() -> Performance {
    stats::STATS.summary()
}

/// The times of the latest frames, for a chart.
pub fn frame_times() -> FrameTimes {
    stats::STATS.frame_times()
}
