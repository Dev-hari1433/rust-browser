//! The object and types exported to Kotlin.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use browser_core::{BrowserConfig, SessionSnapshot, Tab, TabState};
use browser_engine::{EditKey, EngineCommand, EngineHandle, EngineOptions, TouchPhase};
use browser_net::{DohConfig, PolicyEngine};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::controller::{Controller, Input};
use crate::logging;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrowserError {
    #[error("the browser could not be started: {0}")]
    Start(String),
}

impl BrowserError {
    fn start(error: impl ToString) -> Self {
        Self::Start(error.to_string())
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserOptions {
    /// Private directory for the configuration, session and site data.
    pub data_dir: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum LoadState {
    Blank,
    Loading,
    Interactive,
    Complete,
    Crashed,
}

impl From<TabState> for LoadState {
    fn from(state: TabState) -> Self {
        match state {
            // Closed tabs are removed before anything can look at them.
            TabState::Blank | TabState::Closed => Self::Blank,
            TabState::Loading => Self::Loading,
            TabState::Interactive => Self::Interactive,
            TabState::Complete => Self::Complete,
            TabState::Crashed => Self::Crashed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabInfo {
    pub id: u64,
    pub url: Option<String>,
    pub title: Option<String>,
    pub state: LoadState,
    /// From 0 to 100.
    pub progress: u8,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

impl From<&Tab> for TabInfo {
    fn from(tab: &Tab) -> Self {
        Self {
            id: tab.id().0,
            url: tab.url().map(ToString::to_string),
            title: tab.title().map(str::to_owned),
            state: tab.state().into(),
            progress: tab.progress(),
            can_go_back: tab.history().can_go_back(),
            can_go_forward: tab.history().can_go_forward(),
        }
    }
}

/// Everything the UI draws. Always complete, so a missed update is harmless.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct BrowserState {
    pub active_tab: Option<TabInfo>,
    pub tab_count: u32,
    /// Requests stopped since launch.
    pub blocked_requests: u64,
}

/// Implemented in Kotlin. Called on a background thread; must not block.
#[uniffi::export(with_foreign)]
pub trait BrowserListener: Send + Sync {
    fn on_state_changed(&self, state: BrowserState);
    fn on_keyboard_requested(&self, multiline: bool);
    fn on_keyboard_dismissed(&self);
    /// Something the user asked for could not be done.
    fn on_message(&self, message: String);
    /// Nothing will load until the app is restarted.
    fn on_engine_failed(&self, reason: String);
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum Touch {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum Key {
    Backspace,
    Delete,
    Enter,
    Tab,
    Left,
    Right,
    Up,
    Down,
}

/// Lets JNI code find an engine from a number that is safe to hold in Java.
static ENGINES: Mutex<Option<HashMap<u64, EngineHandle>>> = Mutex::new(None);

fn with_engines<T>(action: impl FnOnce(&mut HashMap<u64, EngineHandle>) -> T) -> T {
    let mut engines = ENGINES.lock().unwrap_or_else(PoisonError::into_inner);
    action(engines.get_or_insert_default())
}

#[cfg(target_os = "android")]
pub(crate) fn engine_for_token(token: u64) -> Option<EngineHandle> {
    with_engines(|engines| engines.get(&token).cloned())
}

#[derive(uniffi::Object)]
pub struct Browser {
    token: u64,
    inputs: UnboundedSender<Input>,
    engine: EngineHandle,
    /// `None` only while being dropped.
    runtime: Option<Runtime>,
}

#[uniffi::export]
impl Browser {
    /// Loads the profile and starts the engine. Reads files, so call it from a
    /// background thread. Works once per process: keep the object for as long as
    /// the process lives.
    #[uniffi::constructor]
    pub fn new(
        options: BrowserOptions,
        listener: Arc<dyn BrowserListener>,
    ) -> Result<Arc<Self>, BrowserError> {
        logging::init();
        let data_dir = PathBuf::from(options.data_dir);
        std::fs::create_dir_all(&data_dir).map_err(BrowserError::start)?;

        // A damaged file must not lock the user out of their browser.
        let config = BrowserConfig::load(&data_dir.join("config.json")).unwrap_or_else(|error| {
            tracing::error!(%error, "using the default configuration");
            BrowserConfig::default()
        });
        match DohConfig::from_config(&config) {
            Ok(doh) if doh.is_enforceable() => {}
            Ok(doh) => tracing::warn!(
                mode = ?doh.mode,
                "DNS-over-HTTPS is configured but not supported yet; using system DNS"
            ),
            Err(error) => tracing::warn!(%error, "ignoring the DNS-over-HTTPS configuration"),
        }
        let session_path = data_dir.join("session.json");
        let session = if config.restore_session {
            SessionSnapshot::load(&session_path).unwrap_or_else(|error| {
                tracing::error!(%error, "could not restore the previous session");
                None
            })
        } else {
            None
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("browser-core")
            .enable_time()
            .build()
            .map_err(BrowserError::start)?;
        let (inputs, receiver) = mpsc::unbounded_channel();
        let policy = Arc::new(PolicyEngine::from_config(&config));
        let controller =
            Controller::new(config, session_path, policy.clone()).map_err(BrowserError::start)?;
        let events = inputs.clone();
        let engine = EngineHandle::start_servo(
            EngineOptions {
                data_dir: data_dir.join("engine"),
                policy,
                global_privacy_control: controller.config().global_privacy_control,
                tab_ids: controller.tab_ids(),
            },
            Arc::new(move |event| {
                let _ = events.send(Input::Engine(event));
            }),
        )
        .map_err(BrowserError::start)?;
        controller.spawn(runtime.handle(), engine.clone(), session, receiver, listener);

        static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        with_engines(|engines| engines.insert(token, engine.clone()));
        Ok(Arc::new(Self { token, inputs, engine, runtime: Some(runtime) }))
    }

    /// Identifies this browser to `NativeSurface.attach`.
    pub fn surface_token(&self) -> u64 {
        self.token
    }

    pub fn resize_surface(&self, width: u32, height: u32) {
        self.command(EngineCommand::ResizeSurface { width, height });
    }

    pub fn detach_surface(&self) {
        self.command(EngineCommand::DetachSurface);
    }

    /// Loads what the user typed: an address or search terms.
    pub fn open(&self, input: String) {
        self.input(Input::Open(input));
    }

    pub fn open_in_new_tab(&self, input: String) {
        self.input(Input::OpenInNewTab(input));
    }

    pub fn reload(&self) {
        self.input(Input::Reload);
    }

    pub fn stop(&self) {
        self.input(Input::Stop);
    }

    pub fn go_back(&self) {
        self.input(Input::Back);
    }

    pub fn go_forward(&self) {
        self.input(Input::Forward);
    }

    pub fn go_home(&self) {
        self.input(Input::Home);
    }

    pub fn close_tab(&self) {
        self.input(Input::CloseActiveTab);
    }

    /// Call when the app moves to the foreground or background.
    pub fn set_visible(&self, visible: bool) {
        self.input(Input::SetVisible(visible));
    }

    pub fn clear_browsing_data(&self) {
        self.input(Input::ClearBrowsingData);
    }

    /// Coordinates are in surface pixels. Goes straight to the engine thread to
    /// keep scrolling latency low.
    pub fn touch(&self, pointer: i32, phase: Touch, x: f32, y: f32) {
        let phase = match phase {
            Touch::Down => TouchPhase::Down,
            Touch::Move => TouchPhase::Move,
            Touch::Up => TouchPhase::Up,
            Touch::Cancel => TouchPhase::Cancel,
        };
        self.command(EngineCommand::Touch { pointer, phase, x, y });
    }

    pub fn insert_text(&self, text: String) {
        self.command(EngineCommand::InsertText(text));
    }

    pub fn press_key(&self, key: Key) {
        let key = match key {
            Key::Backspace => EditKey::Backspace,
            Key::Delete => EditKey::Delete,
            Key::Enter => EditKey::Enter,
            Key::Tab => EditKey::Tab,
            Key::Left => EditKey::Left,
            Key::Right => EditKey::Right,
            Key::Up => EditKey::Up,
            Key::Down => EditKey::Down,
        };
        self.command(EngineCommand::PressKey(key));
    }
}

impl Browser {
    /// Direct access to the engine, for tests on a development machine.
    pub fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    fn input(&self, input: Input) {
        // Fails only if the engine died, which the listener was already told.
        let _ = self.inputs.send(input);
    }

    fn command(&self, command: EngineCommand) {
        let _ = self.engine.send(command);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        with_engines(|engines| engines.remove(&self.token));
        self.engine.shut_down();
        if let Some(runtime) = self.runtime.take() {
            // Kotlin may drop the last reference on the UI thread; do not wait.
            runtime.shutdown_background();
        }
    }
}
