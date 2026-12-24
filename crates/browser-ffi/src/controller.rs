//! Connects the browser model, the engine and the user interface.
//!
//! One task owns the session. User actions and engine events arrive through the
//! same queue, so they are handled strictly in order and nothing needs a lock.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use browser_core::{
    BrowserConfig, BrowserEvent, ConfigError, EventBus, SessionError, SessionManager,
    SessionSnapshot, TabId, TabIdAllocator, TabInput, TabState, Url, resolve_input,
};
use browser_engine::{EngineCommand, EngineEvent, EngineHandle, LoadPhase};
use browser_net::PolicyEngine;
use tokio::runtime::Handle;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::browser::{BrowserListener, BrowserState, TabInfo};
use crate::guard::contain;

/// How long to collect changes before writing the session to disk.
const SAVE_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) enum Input {
    Open(String),
    OpenInNewTab(String),
    Reload,
    Stop,
    Back,
    Forward,
    Home,
    CloseActiveTab,
    SetVisible(bool),
    ClearBrowsingData,
    Engine(EngineEvent),
}

/// What the notifier task has to tell the user that is not part of the state.
type Messages = tokio::sync::mpsc::UnboundedSender<String>;

pub(crate) struct Controller {
    config: BrowserConfig,
    homepage: Url,
    session_path: PathBuf,
    policy: Arc<PolicyEngine>,
    bus: EventBus,
    session: SessionManager,
}

impl Controller {
    pub fn new(
        config: BrowserConfig,
        session_path: PathBuf,
        policy: Arc<PolicyEngine>,
    ) -> Result<Self, ConfigError> {
        let homepage = config.homepage_url()?;
        let bus = EventBus::default();
        let session = SessionManager::new(bus.clone());
        Ok(Self { config, homepage, session_path, policy, session, bus })
    }

    pub fn config(&self) -> &BrowserConfig {
        &self.config
    }

    pub fn tab_ids(&self) -> TabIdAllocator {
        self.session.id_allocator()
    }

    pub fn spawn(
        self,
        runtime: &Handle,
        engine: EngineHandle,
        saved: Option<SessionSnapshot>,
        inputs: UnboundedReceiver<Input>,
        listener: Arc<dyn BrowserListener>,
    ) {
        let (state, state_receiver) = watch::channel(BrowserState::default());
        let (messages, message_receiver) = tokio::sync::mpsc::unbounded_channel();
        runtime.spawn(notify(self.bus.subscribe(), state_receiver, message_receiver, listener));
        let running = Running { controller: self, engine, state, messages, save_at: None };
        runtime.spawn(running.run(saved, inputs));
    }
}

struct Running {
    controller: Controller,
    engine: EngineHandle,
    state: watch::Sender<BrowserState>,
    messages: Messages,
    save_at: Option<Instant>,
}

impl Running {
    async fn run(mut self, saved: Option<SessionSnapshot>, mut inputs: UnboundedReceiver<Input>) {
        if let Some(saved) = saved {
            self.session().restore(saved);
        }
        self.show_active_tab();
        self.publish_state();

        loop {
            let save_at = self.save_at;
            tokio::select! {
                input = inputs.recv() => match input {
                    Some(input) => {
                        self.handle(input);
                        self.publish_state();
                    },
                    None => return self.save(),
                },
                () = sleep_until(save_at.unwrap_or_else(Instant::now)), if save_at.is_some() => {
                    self.save();
                },
            }
        }
    }

    fn session(&mut self) -> &mut SessionManager {
        &mut self.controller.session
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Open(text) => self.open(&text, false),
            Input::OpenInNewTab(text) => self.open(&text, true),
            Input::Home => {
                let homepage = self.controller.homepage.clone();
                self.navigate(homepage);
            }
            Input::Reload => self.reload(),
            Input::Stop => self.with_active(EngineCommand::Stop),
            Input::Back => self.with_active(EngineCommand::GoBack),
            Input::Forward => self.with_active(EngineCommand::GoForward),
            Input::CloseActiveTab => {
                if let Some(tab) = self.controller.session.active_id() {
                    self.close(tab);
                }
            }
            Input::SetVisible(visible) => {
                self.send(EngineCommand::SetVisible(visible));
                if !visible {
                    // Android may kill a background app without further notice.
                    self.save();
                }
            }
            Input::ClearBrowsingData => self.send(EngineCommand::ClearBrowsingData),
            Input::Engine(event) => self.handle_engine(event),
        }
    }

    fn handle_engine(&mut self, event: EngineEvent) {
        let bus = &self.controller.bus;
        match event {
            EngineEvent::Load { tab, phase } => {
                let input = match phase {
                    LoadPhase::Started => TabInput::LoadStarted,
                    LoadPhase::HeadParsed => TabInput::HeadParsed,
                    LoadPhase::Finished => TabInput::LoadFinished,
                    LoadPhase::Stopped => TabInput::LoadStopped,
                };
                self.apply(tab, input);
            }
            EngineEvent::UrlChanged { tab, url } => self.apply(tab, TabInput::UrlChanged(url)),
            EngineEvent::TitleChanged { tab, title } => {
                self.apply(tab, TabInput::TitleChanged(title));
                self.save_soon();
            }
            EngineEvent::HistoryChanged { tab, urls, current } => {
                self.apply(tab, TabInput::HistoryChanged { urls, current });
                self.save_soon();
            }
            EngineEvent::ResourceRequested { tab } => self.apply(tab, TabInput::ResourceRequested),
            EngineEvent::RequestBlocked { tab, url, reason } => {
                bus.publish(BrowserEvent::RequestBlocked { tab, url, reason });
            }
            EngineEvent::PopupOpened { tab, opener } => {
                self.session().adopt_popup(tab, opener);
                self.send(EngineCommand::ActivateTab(Some(tab)));
            }
            EngineEvent::CloseRequested { tab } => self.close(tab),
            EngineEvent::PageCrashed { tab, reason } => self.apply(tab, TabInput::Crashed(reason)),
            EngineEvent::KeyboardRequested { tab, multiline } => {
                bus.publish(BrowserEvent::KeyboardRequested { tab, multiline });
            }
            EngineEvent::KeyboardDismissed { tab } => {
                bus.publish(BrowserEvent::KeyboardDismissed { tab });
            }
            EngineEvent::Failed { reason } => bus.publish(BrowserEvent::EngineFailed { reason }),
        }
    }

    fn open(&mut self, text: &str, in_new_tab: bool) {
        match resolve_input(text, &self.controller.config.search_engine) {
            Ok(url) => {
                if in_new_tab {
                    self.session().open(true);
                    self.activate_in_engine();
                }
                self.navigate(url);
            }
            Err(error) => {
                let _ = self.messages.send(error.to_string());
            }
        }
    }

    fn navigate(&mut self, url: Url) {
        let session = &mut self.controller.session;
        let tab = match session.active_id() {
            Some(tab) => tab,
            None => session.open(true),
        };
        self.activate_in_engine();
        self.apply(tab, TabInput::Navigate(url.clone()));
        self.send(EngineCommand::Load { tab, url });
    }

    fn reload(&mut self) {
        let Some(tab) = self.controller.session.active() else { return };
        let (id, crashed, url) = (tab.id(), tab.state() == TabState::Crashed, tab.url().cloned());
        self.apply(id, TabInput::Reload);
        match url {
            // The crashed document cannot reload itself.
            Some(url) if crashed => self.send(EngineCommand::Load { tab: id, url }),
            _ => self.send(EngineCommand::Reload(id)),
        }
    }

    fn close(&mut self, tab: TabId) {
        if let Err(error) = self.session().close(tab) {
            tracing::debug!(%error, "nothing to close");
            return;
        }
        self.send(EngineCommand::CloseTab(tab));
        self.show_active_tab();
        self.save_soon();
    }

    /// Makes the engine show the active tab, loading it if it was restored but
    /// never opened. There is always a tab: without one, the homepage opens.
    fn show_active_tab(&mut self) {
        let Some(tab) = self.controller.session.active() else {
            let homepage = self.controller.homepage.clone();
            return self.navigate(homepage);
        };
        let (id, state, url) = (tab.id(), tab.state(), tab.url().cloned());
        self.activate_in_engine();
        if let (TabState::Blank, Some(url)) = (state, url) {
            self.apply(id, TabInput::Reload);
            self.send(EngineCommand::Load { tab: id, url });
        }
    }

    fn activate_in_engine(&self) {
        self.send(EngineCommand::ActivateTab(self.controller.session.active_id()));
    }

    fn with_active(&self, command: impl FnOnce(TabId) -> EngineCommand) {
        if let Some(tab) = self.controller.session.active_id() {
            self.send(command(tab));
        }
    }

    fn apply(&mut self, tab: TabId, input: TabInput) {
        match self.session().apply(tab, input) {
            Ok(()) => {}
            // Normal: the engine had events in flight when the tab closed or crashed.
            Err(error @ (SessionError::UnknownTab(_) | SessionError::Transition(_))) => {
                tracing::debug!(%error, "ignored a late event");
            }
            Err(error) => tracing::error!(%error, "could not update a tab"),
        }
    }

    fn send(&self, command: EngineCommand) {
        if let Err(error) = self.engine.send(command) {
            tracing::warn!(%error, "engine command dropped");
        }
    }

    fn publish_state(&self) {
        let session = &self.controller.session;
        let state = BrowserState {
            active_tab: session.active().map(TabInfo::from),
            tab_count: u32::try_from(session.tabs().len()).unwrap_or(u32::MAX),
            blocked_requests: self.controller.policy.stats().blocked,
        };
        self.state.send_if_modified(|current| {
            let changed = *current != state;
            *current = state;
            changed
        });
    }

    /// Schedules a save without postponing one that is already due.
    fn save_soon(&mut self) {
        self.save_at.get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }

    fn save(&mut self) {
        self.save_at = None;
        if !self.controller.config.restore_session {
            return;
        }
        if let Err(error) = self.controller.session.snapshot().save(&self.controller.session_path) {
            tracing::error!(%error, "could not save the session");
        }
    }
}

/// Calls the listener. A separate task, so that a slow listener delays only
/// itself; it then receives the latest state instead of every one it missed.
async fn notify(
    mut events: broadcast::Receiver<BrowserEvent>,
    mut state: watch::Receiver<BrowserState>,
    mut messages: tokio::sync::mpsc::UnboundedReceiver<String>,
    listener: Arc<dyn BrowserListener>,
) {
    // UniFFI turns an exception thrown by the listener into a panic.
    let call = |action: &dyn Fn(&dyn BrowserListener)| {
        contain("browser listener", || action(&*listener));
    };
    loop {
        tokio::select! {
            changed = state.changed() => {
                if changed.is_err() {
                    return;
                }
                let latest = state.borrow_and_update().clone();
                call(&|listener| listener.on_state_changed(latest.clone()));
            },
            event = events.recv() => match event {
                Ok(event) => notify_event(event, &call),
                Err(RecvError::Lagged(missed)) => tracing::warn!(missed, "listener fell behind"),
                Err(RecvError::Closed) => return,
            },
            Some(message) = messages.recv() => {
                call(&|listener| listener.on_message(message.clone()));
            },
        }
    }
}

type Notification<'a> = &'a dyn Fn(&dyn BrowserListener);

fn notify_event(event: BrowserEvent, call: &dyn Fn(Notification)) {
    match event {
        BrowserEvent::KeyboardRequested { multiline, .. } => {
            call(&|listener| listener.on_keyboard_requested(multiline));
        }
        BrowserEvent::KeyboardDismissed { .. } => {
            call(&|listener| listener.on_keyboard_dismissed());
        }
        BrowserEvent::EngineFailed { reason } => {
            call(&|listener| listener.on_engine_failed(reason.clone()));
        }
        // Everything else is part of `BrowserState`.
        _ => {}
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};

    use browser_engine::{EngineError, RenderBackend};

    use super::*;
    use crate::browser::LoadState;

    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Reports what the controller asks of the engine.
    struct Recorder(Sender<String>);

    impl RenderBackend for Recorder {
        fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError> {
            let line = match command {
                EngineCommand::Load { tab, url } => format!("load {tab} {url}"),
                EngineCommand::ActivateTab(Some(tab)) => format!("activate {tab}"),
                EngineCommand::CloseTab(tab) => format!("close {tab}"),
                other => format!("{other:?}"),
            };
            let _ = self.0.send(line);
            Ok(())
        }

        fn pump(&mut self) {}
    }

    struct Listener(Mutex<Sender<String>>, Mutex<Sender<BrowserState>>);

    impl Listener {
        fn note(&self, text: impl Into<String>) {
            let _ = self.0.lock().unwrap().send(text.into());
        }
    }

    impl BrowserListener for Listener {
        fn on_state_changed(&self, state: BrowserState) {
            let _ = self.1.lock().unwrap().send(state);
        }
        fn on_keyboard_requested(&self, multiline: bool) {
            self.note(format!("keyboard {multiline}"));
        }
        fn on_keyboard_dismissed(&self) {
            self.note("no keyboard");
        }
        fn on_message(&self, message: String) {
            self.note(message);
        }
        #[expect(clippy::panic)]
        fn on_engine_failed(&self, reason: String) {
            self.note(reason);
            panic!("like an exception thrown by Kotlin");
        }
    }

    struct Fixture {
        inputs: tokio::sync::mpsc::UnboundedSender<Input>,
        commands: Receiver<String>,
        notes: Receiver<String>,
        states: Receiver<BrowserState>,
        tab_ids: TabIdAllocator,
        directory: tempfile::TempDir,
        _runtime: tokio::runtime::Runtime,
    }

    impl Fixture {
        fn start(saved: Option<SessionSnapshot>) -> Self {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_time()
                .build()
                .unwrap();
            let directory = tempfile::tempdir().unwrap();
            let (commands_sender, commands) = mpsc::channel();
            let (notes_sender, notes) = mpsc::channel();
            let (states_sender, states) = mpsc::channel();
            let (inputs, receiver) = tokio::sync::mpsc::unbounded_channel();
            let config =
                BrowserConfig { homepage: "https://home.test/".into(), ..Default::default() };
            let policy = Arc::new(PolicyEngine::from_config(&config));
            let path = directory.path().join("session.json");
            let controller = Controller::new(config, path, policy).unwrap();
            let tab_ids = controller.tab_ids();
            let engine =
                EngineHandle::start(Arc::new(|_| {}), move |_| Recorder(commands_sender)).unwrap();
            let listener = Listener(Mutex::new(notes_sender), Mutex::new(states_sender));
            controller.spawn(runtime.handle(), engine, saved, receiver, Arc::new(listener));
            Self { inputs, commands, notes, states, tab_ids, directory, _runtime: runtime }
        }

        fn send(&self, input: Input) {
            self.inputs.send(input).unwrap();
        }

        fn expect_commands(&self, expected: &[&str]) {
            for expected in expected {
                assert_eq!(self.commands.recv_timeout(TIMEOUT).unwrap(), *expected);
            }
        }

        fn wait_for_state(&self, matches: impl Fn(&BrowserState) -> bool) -> BrowserState {
            loop {
                let state = self.states.recv_timeout(TIMEOUT).unwrap();
                if matches(&state) {
                    return state;
                }
            }
        }
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn starts_at_the_homepage_and_follows_the_engine() {
        let fixture = Fixture::start(None);
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
        fixture.send(Input::Open("example.com".into()));
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://example.com/"]);

        let tab = TabId(1);
        let urls = vec![url("https://home.test/"), url("https://example.com/")];
        fixture.send(Input::Engine(EngineEvent::HistoryChanged { tab, urls, current: 1 }));
        fixture.send(Input::Engine(EngineEvent::Load { tab, phase: LoadPhase::Finished }));
        let state = fixture.wait_for_state(|state| {
            state.active_tab.as_ref().is_some_and(|tab| tab.state == LoadState::Complete)
        });
        let info = state.active_tab.unwrap();
        assert_eq!(info.url.as_deref(), Some("https://example.com/"));
        assert!(info.can_go_back && !info.can_go_forward && info.progress == 100);
        fixture.send(Input::Back);
        fixture.expect_commands(&["GoBack"]);
    }

    #[test]
    fn crashed_pages_are_loaded_afresh() {
        let fixture = Fixture::start(None);
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
        let tab = TabId(1);
        fixture.send(Input::Engine(EngineEvent::PageCrashed { tab, reason: "oom".into() }));
        fixture.wait_for_state(|state| {
            state.active_tab.as_ref().is_some_and(|tab| tab.state == LoadState::Crashed)
        });
        fixture.send(Input::Reload);
        fixture.expect_commands(&["load tab-1 https://home.test/"]);
        fixture.send(Input::Reload);
        fixture.expect_commands(&["Reload"]);
    }

    #[test]
    fn popups_open_and_close_as_tabs() {
        let fixture = Fixture::start(None);
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
        let (tab, opener) = (fixture.tab_ids.next_id(), TabId(1));
        fixture.send(Input::Engine(EngineEvent::PopupOpened { tab, opener }));
        fixture.expect_commands(&["activate tab-2"]);
        fixture.wait_for_state(|state| state.tab_count == 2);
        fixture.send(Input::CloseActiveTab);
        fixture.expect_commands(&["close tab-2", "activate tab-1"]);
        fixture.send(Input::CloseActiveTab);
        fixture.expect_commands(&[
            "close tab-1",
            "activate tab-3",
            "load tab-3 https://home.test/",
        ]);
    }

    #[test]
    fn restored_tabs_load_only_when_shown() {
        let mut session = SessionManager::default();
        for path in ["a", "b"] {
            let tab = session.open(true);
            let urls = vec![url(&format!("https://example.com/{path}"))];
            session.apply(tab, TabInput::HistoryChanged { urls, current: 0 }).unwrap();
        }
        let fixture = Fixture::start(Some(session.snapshot()));
        fixture.expect_commands(&["activate tab-2", "load tab-2 https://example.com/b"]);

        // Going to the background saves at once.
        fixture.send(Input::SetVisible(false));
        fixture.expect_commands(&["SetVisible"]);
        fixture.send(Input::CloseActiveTab);
        fixture.expect_commands(&[
            "close tab-2",
            "activate tab-1",
            "load tab-1 https://example.com/a",
        ]);
        let saved =
            SessionSnapshot::load(&fixture.directory.path().join("session.json")).unwrap().unwrap();
        assert_eq!((saved.tabs.len(), saved.active), (2, Some(1)));
    }

    #[test]
    fn messages_reach_the_listener_even_after_it_misbehaves() {
        let fixture = Fixture::start(None);
        let note = || fixture.notes.recv_timeout(TIMEOUT).unwrap();
        fixture.send(Input::Engine(EngineEvent::Failed { reason: "bug".into() }));
        assert_eq!(note(), "bug");
        fixture
            .send(Input::Engine(EngineEvent::KeyboardRequested { tab: TabId(1), multiline: true }));
        assert_eq!(note(), "keyboard true");
        fixture.send(Input::Open("javascript:alert(1)".into()));
        assert!(note().contains("javascript"));
    }
}
