//! What the engine draws into, and surviving the loss of it.
//!
//! Android destroys the window surface whenever the app is hidden and creates a
//! new one later. The GL context, and with it every texture and glyph cache,
//! outlives that; only the window binding is exchanged.

use std::rc::Rc;

use dpi::PhysicalSize;
use servo::{RenderingContext, SoftwareRenderingContext};

use crate::backend::EngineError;

pub enum SurfaceTarget {
    /// Software rendering into memory, for tests on a development machine.
    Headless { width: u32, height: u32 },
    /// An Android window. The engine keeps its own reference for as long as it
    /// draws, so the Java side may let go at any time.
    #[cfg(target_os = "android")]
    Window { window: ndk::native_window::NativeWindow, width: u32, height: u32 },
}

impl SurfaceTarget {
    pub(crate) fn size(&self) -> PhysicalSize<u32> {
        let (width, height) = match self {
            Self::Headless { width, height } => (*width, *height),
            #[cfg(target_os = "android")]
            Self::Window { width, height, .. } => (*width, *height),
        };
        PhysicalSize::new(width.max(1), height.max(1))
    }
}

enum Context {
    Headless(Rc<SoftwareRenderingContext>),
    #[cfg(target_os = "android")]
    Window {
        context: Rc<servo::WindowRenderingContext>,
        /// Keeps the `ANativeWindow` behind the current `EGLSurface` alive.
        window: Option<ndk::native_window::NativeWindow>,
    },
}

pub(crate) struct Surface {
    context: Context,
    attached: bool,
}

impl Surface {
    pub fn new(target: SurfaceTarget) -> Result<Self, EngineError> {
        let size = target.size();
        let context = match target {
            SurfaceTarget::Headless { .. } => {
                Context::Headless(Rc::new(SoftwareRenderingContext::new(size).map_err(failed)?))
            }
            #[cfg(target_os = "android")]
            SurfaceTarget::Window { window, .. } => {
                let context = android::create(&window, size)?;
                Context::Window { context: Rc::new(context), window: Some(window) }
            }
        };
        let surface = Self { context, attached: true };
        surface.rendering_context().make_current().map_err(failed)?;
        Ok(surface)
    }

    pub fn rendering_context(&self) -> Rc<dyn RenderingContext> {
        match &self.context {
            Context::Headless(context) => context.clone(),
            #[cfg(target_os = "android")]
            Context::Window { context, .. } => context.clone(),
        }
    }

    pub fn is_attached(&self) -> bool {
        self.attached
    }

    /// Continues drawing into a new target of the same kind.
    pub fn attach(&mut self, target: SurfaceTarget) -> Result<(), EngineError> {
        self.detach();
        match (&mut self.context, target) {
            (Context::Headless(_), SurfaceTarget::Headless { .. }) => {}
            #[cfg(target_os = "android")]
            (Context::Window { context, window }, target @ SurfaceTarget::Window { .. }) => {
                let size = target.size();
                let SurfaceTarget::Window { window: new_window, .. } = target else {
                    unreachable!("matched above");
                };
                android::rebind(context, &new_window, size)?;
                *window = Some(new_window);
            }
            #[cfg(target_os = "android")]
            _ => return Err(EngineError::Surface("surface kinds cannot be mixed".into())),
        }
        self.attached = true;
        Ok(())
    }

    /// Shows what was drawn. Returns whether there still is a window to show it in.
    pub fn present(&mut self) -> bool {
        match &self.context {
            Context::Headless(context) => context.present(),
            #[cfg(target_os = "android")]
            Context::Window { .. } => {
                if !android::present() {
                    // The app has let go of the window, and will say so soon. Some drivers
                    // crash if they get another frame for it.
                    tracing::debug!("the window is gone");
                    self.attached = false;
                }
            }
        }
        self.attached
    }

    /// Releases the window, but keeps the GL context and its resources.
    pub fn detach(&mut self) {
        self.attached = false;
        #[cfg(target_os = "android")]
        if let Context::Window { context, window: window @ Some(_) } = &mut self.context {
            if let Err(error) = context.take_window() {
                tracing::warn!(?error, "could not release the window surface");
            }
            // Only after the EGLSurface that refers to it is gone.
            *window = None;
        }
    }
}

fn failed(error: impl std::fmt::Debug) -> EngineError {
    EngineError::Surface(format!("{error:?}"))
}

#[cfg(target_os = "android")]
mod android {
    use std::ffi::c_void;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    use dpi::PhysicalSize;
    use ndk::native_window::NativeWindow;
    use raw_window_handle::{DisplayHandle, HasWindowHandle};
    use servo::WindowRenderingContext;

    use super::failed;
    use crate::backend::EngineError;
    use crate::engine_thread::panic_message;
    use crate::vsync::VsyncRefreshDriver;

    /// The app may destroy a surface before the engine gets to see it. Surfman
    /// asserts that window surfaces can be created, so that has to be contained:
    /// losing the race is normal, and the next surface will work.
    fn contain<T>(action: impl FnOnce() -> Result<T, EngineError>) -> Result<T, EngineError> {
        catch_unwind(AssertUnwindSafe(action))
            .unwrap_or_else(|panic| Err(EngineError::Surface(panic_message(&*panic))))
    }

    #[link(name = "EGL")]
    unsafe extern "C" {
        fn eglGetCurrentDisplay() -> *mut c_void;
        fn eglGetCurrentSurface(which: i32) -> *mut c_void;
        fn eglSwapBuffers(display: *mut c_void, surface: *mut c_void) -> u32;
    }

    /// What `RenderingContext::present` does, which keeps failures to itself.
    pub fn present() -> bool {
        const EGL_DRAW: i32 = 0x3059;
        // SAFETY: Painting has just made the context current on this thread. Without one
        // the calls fail, as they do for a window that is gone.
        unsafe { eglSwapBuffers(eglGetCurrentDisplay(), eglGetCurrentSurface(EGL_DRAW)) != 0 }
    }

    pub fn create(
        window: &NativeWindow,
        size: PhysicalSize<u32>,
    ) -> Result<WindowRenderingContext, EngineError> {
        contain(|| {
            WindowRenderingContext::new_with_refresh_driver(
                DisplayHandle::android(),
                window.window_handle().map_err(failed)?,
                size,
                Rc::new(VsyncRefreshDriver::start()?),
            )
            .map_err(failed)
        })
    }

    pub fn rebind(
        context: &WindowRenderingContext,
        window: &NativeWindow,
        size: PhysicalSize<u32>,
    ) -> Result<(), EngineError> {
        contain(|| {
            context.set_window(window.window_handle().map_err(failed)?, size).map_err(failed)
        })
    }
}
