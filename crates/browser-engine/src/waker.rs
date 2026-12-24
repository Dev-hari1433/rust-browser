use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use servo::EventLoopWaker;

use crate::engine_thread::Message;

/// Wakes the engine thread from any of the engine's own threads.
///
/// Servo wakes the embedder far more often than the loop can turn, so wake-ups
/// are coalesced: at most one is queued at a time.
#[derive(Clone)]
pub struct EngineWaker {
    sender: Sender<Message>,
    queued: Arc<AtomicBool>,
}

impl EngineWaker {
    pub(crate) fn new(sender: Sender<Message>) -> Self {
        Self { sender, queued: Arc::default() }
    }

    pub fn wake(&self) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            // Fails only while the engine thread is shutting down.
            let _ = self.sender.send(Message::Wake);
        }
    }

    /// Must run *before* the engine is pumped, so that a wake-up arriving during
    /// the pump queues another turn instead of being lost.
    pub(crate) fn acknowledge(&self) {
        self.queued.store(false, Ordering::Release);
    }
}

impl EventLoopWaker for EngineWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        EngineWaker::wake(self);
    }
}
