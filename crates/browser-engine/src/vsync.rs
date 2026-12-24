//! Paces animations, scrolling and flings with the display.
//!
//! `AChoreographer` delivers callbacks to a looper, so a small thread owns one.
//! It follows the panel's real refresh rate (60, 90, 120 Hz or variable) and
//! sleeps whenever nothing on the page is moving.

use std::ffi::{c_long, c_void};
#[cfg(target_pointer_width = "64")]
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::{mem, ptr, thread};

use ndk::looper::{ForeignLooper, ThreadLooper};
use servo::RefreshDriver;

use crate::backend::EngineError;
#[cfg(target_pointer_width = "64")]
use crate::stats::STATS;

type FrameCallback = Box<dyn Fn() + Send>;

#[derive(Default)]
struct Pending {
    callbacks: Vec<FrameCallback>,
    /// A choreographer callback is already on its way.
    scheduled: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared(Mutex<Pending>);

impl Shared {
    fn with<T>(&self, action: impl FnOnce(&mut Pending) -> T) -> T {
        action(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn take_callbacks(&self) -> Vec<FrameCallback> {
        self.with(|pending| {
            pending.scheduled = false;
            mem::take(&mut pending.callbacks)
        })
    }
}

pub(crate) struct VsyncRefreshDriver {
    shared: Arc<Shared>,
    looper: ForeignLooper,
}

impl VsyncRefreshDriver {
    pub fn start() -> Result<Self, EngineError> {
        let shared = Arc::new(Shared::default());
        let (sender, receiver) = mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        thread::Builder::new().name("browser-vsync".into()).spawn(move || {
            let looper = ThreadLooper::prepare();
            if sender.send(looper.as_foreign().clone()).is_ok() {
                run(&looper, &thread_shared);
            }
        })?;
        let looper = receiver
            .recv()
            .map_err(|_| EngineError::Surface("the vsync thread did not start".into()))?;
        Ok(Self { shared, looper })
    }
}

impl RefreshDriver for VsyncRefreshDriver {
    fn observe_next_frame(&self, callback: Box<dyn Fn() + Send + 'static>) {
        self.shared.with(|pending| pending.callbacks.push(callback));
        self.looper.wake();
    }
}

impl Drop for VsyncRefreshDriver {
    fn drop(&mut self) {
        self.shared.with(|pending| pending.stop = true);
        self.looper.wake();
    }
}

fn run(looper: &ThreadLooper, shared: &Arc<Shared>) {
    // SAFETY: This thread has a looper, which is all that is required.
    let choreographer = unsafe { ndk_sys::AChoreographer_getInstance() };
    loop {
        let (stop, schedule) = shared.with(|pending| {
            let schedule = !pending.callbacks.is_empty() && !pending.scheduled;
            pending.scheduled |= schedule;
            (pending.stop, schedule)
        });
        if stop {
            return;
        }
        if schedule {
            if choreographer.is_null() {
                // Without vsync, run unpaced; `eglSwapBuffers` still throttles.
                shared.take_callbacks().iter().for_each(|callback| callback());
            } else {
                let data = Arc::into_raw(shared.clone()).cast_mut().cast::<c_void>();
                // SAFETY: `data` is a strong reference that `on_frame` takes back.
                // If the thread ends first it is leaked, never freed too early.
                unsafe {
                    ndk_sys::AChoreographer_postFrameCallback(choreographer, Some(on_frame), data)
                };
            }
        }
        // Returns after a frame callback ran or `observe_next_frame` woke us.
        if let Err(error) = looper.poll_once() {
            tracing::error!(?error, "the vsync looper failed");
            shared.take_callbacks().iter().for_each(|callback| callback());
            return;
        }
    }
}

/// The shortest time between two refreshes is that of the display; longer ones happen
/// when a frame was skipped. If they stay longer, the display has slowed down.
#[cfg(target_pointer_width = "64")]
fn measure_refresh(frame_time: i64) {
    const TOLERANCE: i64 = 500_000;
    static LAST: AtomicI64 = AtomicI64::new(0);
    static PERIOD: AtomicI64 = AtomicI64::new(i64::MAX);
    static LONGER: AtomicI64 = AtomicI64::new(0);
    let found = frame_time - LAST.swap(frame_time, Ordering::Relaxed);
    // Between 30 and 250 Hz, so that nonsense is left out.
    if !(4_000_000..34_000_000).contains(&found) {
        return;
    }
    let period = PERIOD.load(Ordering::Relaxed);
    if period != i64::MAX && found > period + TOLERANCE {
        if LONGER.fetch_add(1, Ordering::Relaxed) < 60 {
            return;
        }
    } else if period != i64::MAX && found > period - TOLERANCE {
        LONGER.store(0, Ordering::Relaxed);
        return;
    }
    LONGER.store(0, Ordering::Relaxed);
    PERIOD.store(found, Ordering::Relaxed);
    STATS.set_refresh_period((found / 1000) as u32);
}

unsafe extern "C" fn on_frame(frame_time: c_long, data: *mut c_void) {
    // 32-bit systems get only the lower half of the time, which is of no use.
    #[cfg(target_pointer_width = "64")]
    measure_refresh(frame_time);
    #[cfg(not(target_pointer_width = "64"))]
    let _ = frame_time;
    debug_assert_ne!(data, ptr::null_mut());
    // SAFETY: Produced by `Arc::into_raw` in `run`, for exactly one callback.
    let shared = unsafe { Arc::from_raw(data.cast_const().cast::<Shared>()) };
    // Servo's callbacks only set a flag and wake the engine, so cannot panic.
    shared.take_callbacks().iter().for_each(|callback| callback());
}
