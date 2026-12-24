//! Hands an `android.view.Surface` to the engine.
//!
//! UniFFI cannot pass Java objects, so this one function is plain JNI. The
//! browser is named by a token instead of a raw pointer: a stale token finds
//! nothing, where a stale pointer would be undefined behaviour.

use browser_engine::{EngineCommand, NativeWindow, SurfaceTarget};
use jni_sys::{JNI_FALSE, JNI_TRUE, JNIEnv, jboolean, jclass, jfloat, jint, jlong, jobject};

use crate::browser::engine_for_token;
use crate::guard::contain;

/// `dev.rustbrowser.engine.NativeSurface.attach`
///
/// Returns whether the surface was handed over.
///
/// # Safety
///
/// Only the Java runtime may call this. It guarantees that `env` belongs to the
/// current thread and that `surface` is a live local reference.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_rustbrowser_engine_NativeSurface_attach(
    env: *mut JNIEnv,
    _class: jclass,
    token: jlong,
    surface: jobject,
    width: jint,
    height: jint,
    density: jfloat,
) -> jboolean {
    let attached = contain("NativeSurface.attach", || {
        if env.is_null() || surface.is_null() {
            return false;
        }
        let Some(engine) = engine_for_token(token.cast_unsigned()) else {
            tracing::warn!("a surface was offered to a browser that does not exist");
            return false;
        };
        // SAFETY: Guaranteed by the caller. The returned window owns a reference
        // of its own, so it stays valid after `surface` is released.
        let Some(window) = (unsafe { NativeWindow::from_surface(env, surface) }) else {
            tracing::warn!("the surface was released before it could be attached");
            return false;
        };
        let target = SurfaceTarget::Window {
            window,
            width: u32::try_from(width).unwrap_or(1),
            height: u32::try_from(height).unwrap_or(1),
        };
        engine.send(EngineCommand::AttachSurface { target, density }).is_ok()
    });
    if attached == Some(true) { JNI_TRUE } else { JNI_FALSE }
}
