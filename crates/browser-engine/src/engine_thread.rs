//! The dedicated thread that owns the rendering backend.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::backend::{
    EngineCommand, EngineError, EngineEvent, EngineOptions, EventSink, RenderBackend,
};
use crate::servo_backend::ServoBackend;
use crate::waker::EngineWaker;

/// WebRender and style resolution recurse deeply on complex pages.
const STACK_SIZE: usize = 8 * 1024 * 1024;

pub(crate) enum Message {
    Command(EngineCommand),
    Wake,
    Shutdown,
}

/// A cheap, thread-safe, non-blocking reference to the engine thread.
#[derive(Clone)]
pub struct EngineHandle {
    sender: Sender<Message>,
}

impl EngineHandle {
    /// Starts Servo. Its global state can be initialised only once per process,
    /// so keep the handle for as long as the process lives.
    pub fn start_servo(options: EngineOptions, events: EventSink) -> Result<Self, EngineError> {
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::AcqRel) {
            return Err(EngineError::AlreadyStarted);
        }
        Self::start(events.clone(), move |waker| ServoBackend::new(options, waker, events))
    }

    /// Starts an engine thread around any backend. `create` runs on that thread.
    pub fn start<B: RenderBackend>(
        events: EventSink,
        create: impl FnOnce(EngineWaker) -> B + Send + 'static,
    ) -> Result<Self, EngineError> {
        let (sender, receiver) = mpsc::channel();
        let waker = EngineWaker::new(sender.clone());
        thread::Builder::new().name("browser-engine".into()).stack_size(STACK_SIZE).spawn(
            move || {
                let run = AssertUnwindSafe(|| run(create(waker.clone()), &waker, &receiver));
                if let Err(panic) = catch_unwind(run) {
                    let reason = panic_message(&*panic);
                    tracing::error!(reason, "the engine thread panicked");
                    events(EngineEvent::Failed { reason });
                }
            },
        )?;
        Ok(Self { sender })
    }

    pub fn send(&self, command: EngineCommand) -> Result<(), EngineError> {
        self.sender.send(Message::Command(command)).map_err(|_| EngineError::Stopped)
    }

    /// Asks the engine to close every page and finish, without waiting for it.
    pub fn shut_down(&self) {
        let _ = self.sender.send(Message::Shutdown);
    }
}

fn run(mut backend: impl RenderBackend, waker: &EngineWaker, receiver: &Receiver<Message>) {
    // Sleeps until there is something to do; there is no polling.
    while let Ok(first) = receiver.recv() {
        // Take everything that is waiting so a burst of touch events costs one
        // turn of the engine rather than one each.
        for message in std::iter::once(first).chain(receiver.try_iter()) {
            match message {
                Message::Wake => waker.acknowledge(),
                Message::Shutdown => return,
                Message::Command(command) => {
                    let name = format!("{command:?}");
                    if let Err(error) = backend.execute(command) {
                        tracing::warn!(command = name, %error, "engine command failed");
                    }
                },
            }
        }
        backend.pump();
    }
}

pub(crate) fn panic_message(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);

    struct FakeBackend {
        log: Sender<String>,
        waker: EngineWaker,
        rewake: bool,
    }

    impl RenderBackend for FakeBackend {
        fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError> {
            match command {
                EngineCommand::DetachSurface => return Err(EngineError::NoSurface),
                EngineCommand::ClearBrowsingData => panic!("boom"),
                EngineCommand::SetVisible(_) => self.rewake = true,
                _ => {},
            }
            self.log.send(format!("{command:?}")).unwrap();
            Ok(())
        }

        fn pump(&mut self) {
            if std::mem::take(&mut self.rewake) {
                self.waker.wake();
                self.waker.wake();
            }
            self.log.send("pump".into()).unwrap();
        }
    }

    fn start() -> (EngineHandle, Receiver<String>, Receiver<EngineEvent>) {
        let (log, logged) = mpsc::channel();
        let (sink, events) = mpsc::channel();
        let sink: EventSink = Arc::new(move |event| sink.send(event).unwrap());
        let handle = EngineHandle::start(sink, move |waker| FakeBackend {
            log,
            waker,
            rewake: false,
        })
        .unwrap();
        (handle, logged, events)
    }

    fn next(log: &Receiver<String>) -> String {
        log.recv_timeout(TIMEOUT).unwrap()
    }

    #[test]
    fn commands_run_in_order_and_failures_are_not_fatal() {
        let (handle, log, _events) = start();
        handle.send(EngineCommand::DetachSurface).unwrap();
        handle.send(EngineCommand::ActivateTab(None)).unwrap();
        handle.send(EngineCommand::InsertText("x".into())).unwrap();
        let commands: Vec<_> =
            std::iter::from_fn(|| Some(next(&log))).filter(|line| line != "pump").take(2).collect();
        assert_eq!(commands, ["ActivateTab", "InsertText"]);
    }

    #[test]
    fn a_wake_during_a_pump_causes_exactly_one_more() {
        let (handle, log, _events) = start();
        handle.send(EngineCommand::SetVisible(true)).unwrap();
        assert_eq!([next(&log), next(&log), next(&log)], ["SetVisible", "pump", "pump"]);
        assert!(log.recv_timeout(Duration::from_millis(100)).is_err(), "the loop must sleep");
    }

    #[test]
    fn a_panic_is_reported_and_later_sends_fail_cleanly() {
        let (handle, log, events) = start();
        handle.send(EngineCommand::ClearBrowsingData).unwrap();
        assert_eq!(
            events.recv_timeout(TIMEOUT).unwrap(),
            EngineEvent::Failed { reason: "boom".into() }
        );
        while log.recv_timeout(TIMEOUT).is_ok() {}
        // The receiver goes away just after the event is delivered.
        let stopped = (0..1000).any(|_| {
            thread::sleep(Duration::from_millis(1));
            matches!(handle.send(EngineCommand::DetachSurface), Err(EngineError::Stopped))
        });
        assert!(stopped);
    }
}
