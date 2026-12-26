//! The list of downloads and the rules for running them.
//!
//! ```text
//!             ┌────────── Resume / Retry ───────────┐
//!             ▼                                     │
//!   Queued ──slot free──► Running ──Pause──► Paused ┤
//!     │                    │  │                     │
//!     └──Pause──► Paused   │  └──Fail──► Failed ────┘
//!                          └──Finish──► Finished ──Saved──► Saved
//! ```
//!
//! Nothing here touches the network or the disk. The methods return [`Action`]s,
//! which the caller must carry out in order.

use std::collections::VecDeque;
use std::fmt;
use std::path::PathBuf;

use thiserror::Error;
use url::Url;

use crate::events::{BrowserEvent, EventBus};

/// Unless the user wants fewer or more.
const MAX_RUNNING: usize = 3;
/// Pages can start downloads, so the number waiting has to end somewhere.
const MAX_PENDING: usize = 100;
/// Ids from here on belong to downloads without a database row. No table gets this
/// far, and they still fit the signed and unsigned types they pass through.
const FIRST_UNRECORDED_ID: i64 = 1 << 62;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DownloadId(pub i64);

impl fmt::Display for DownloadId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "download-{}", self.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DownloadState {
    /// Waiting for one of the running downloads to end.
    Queued,
    Running,
    Paused,
    Failed,
    /// Complete, but still in the app's own directory.
    Finished,
    /// Handed over to the device's shared Downloads folder.
    Saved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub id: DownloadId,
    pub url: Url,
    pub file_name: String,
    pub mime: Option<String>,
    pub received: u64,
    /// Unknown until the server says so, which it may never do.
    pub total: Option<u64>,
    pub state: DownloadState,
    /// Why it failed.
    pub error: Option<String>,
    /// Where the data goes until it is saved.
    pub part_path: PathBuf,
    /// Android's address of the saved file.
    pub public_uri: Option<String>,
    /// Android's address of the folder that the user chose for this one.
    pub folder: Option<String>,
    /// Started from a private tab. The caller must not record it.
    pub private: bool,
    /// `ETag` or `Last-Modified`, to resume only if the file is still the same.
    pub validator: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewDownload {
    /// The id of its database row, or `None` if it has none, as for private ones.
    pub id: Option<DownloadId>,
    pub url: Url,
    pub file_name: String,
    /// The user chose the name, so that of the server does not matter.
    pub named: bool,
    pub mime: Option<String>,
    pub part_path: PathBuf,
    pub folder: Option<String>,
    pub private: bool,
}

/// What the server's response revealed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadResponse {
    /// Keeps the current name or type if the server did not give one.
    pub file_name: Option<String>,
    pub mime: Option<String>,
    /// 0 if the server started over instead of resuming.
    pub received: u64,
    pub total: Option<u64>,
    pub validator: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use = "the caller has to carry it out"]
pub enum Action {
    /// Fetch the file, continuing after what is already in `part_path`.
    Start(DownloadId),
    /// Stop fetching. Wait for that before the next action, which may delete or
    /// reuse the file.
    Abort(DownloadId),
    DeleteFile(PathBuf),
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum DownloadError {
    #[error("{0} does not exist")]
    Unknown(DownloadId),
    #[error("{0} exists already")]
    Duplicate(DownloadId),
    #[error("too many downloads are waiting")]
    TooMany,
    #[error("{id} cannot {operation} while {state:?}")]
    WrongState { id: DownloadId, state: DownloadState, operation: &'static str },
}

/// Owns every [`Download`] and publishes an event for each change.
///
/// Reports about a download that was paused or cancelled meanwhile are normal; they
/// return an error that the caller can ignore.
#[derive(Debug)]
pub struct DownloadManager {
    downloads: Vec<Download>,
    /// Exactly the downloads that are `Queued`, next one first.
    queue: VecDeque<DownloadId>,
    next_unrecorded: i64,
    max_running: usize,
    /// Those whose names the user chose.
    named: Vec<DownloadId>,
    bus: EventBus,
}

impl DownloadManager {
    pub fn new(bus: EventBus) -> Self {
        Self {
            downloads: Vec::new(),
            queue: VecDeque::new(),
            next_unrecorded: FIRST_UNRECORDED_ID,
            max_running: MAX_RUNNING,
            named: Vec::new(),
            bus,
        }
    }

    /// How many may run at the same time. Those that run already go on.
    pub fn set_max_running(&mut self, count: usize) -> Vec<Action> {
        self.max_running = count.max(1);
        self.start_next()
    }

    /// Gives a download another name, which its file gets when it is saved. One that is
    /// saved already has to be renamed by the caller first.
    pub fn rename(&mut self, id: DownloadId, name: String) -> Result<(), DownloadError> {
        self.find(id)?.file_name = name;
        self.named.push(id);
        self.changed(id);
        Ok(())
    }

    /// Oldest first.
    pub fn downloads(&self) -> &[Download] {
        &self.downloads
    }

    pub fn get(&self, id: DownloadId) -> Option<&Download> {
        self.downloads.iter().find(|download| download.id == id)
    }

    /// Adds the records of an earlier run. What was running or waiting is paused, so
    /// that opening the browser never uses mobile data by surprise.
    pub fn restore(&mut self, records: impl IntoIterator<Item = Download>) {
        for mut download in records {
            if self.get(download.id).is_some() {
                continue;
            }
            if matches!(download.state, DownloadState::Queued | DownloadState::Running) {
                download.state = DownloadState::Paused;
            }
            let id = download.id;
            self.downloads.push(download);
            // Resuming must not give it another name than the one in the list.
            self.named.push(id);
            self.changed(id);
        }
    }

    pub fn add(&mut self, new: NewDownload) -> Result<(DownloadId, Vec<Action>), DownloadError> {
        if self.queue.len() >= MAX_PENDING {
            return Err(DownloadError::TooMany);
        }
        let id = new.id.unwrap_or(DownloadId(self.next_unrecorded));
        if self.get(id).is_some() {
            return Err(DownloadError::Duplicate(id));
        }
        if new.id.is_none() {
            self.next_unrecorded += 1;
        }
        self.downloads.push(Download {
            id,
            url: new.url,
            file_name: new.file_name,
            mime: new.mime,
            received: 0,
            total: None,
            state: DownloadState::Queued,
            error: None,
            part_path: new.part_path,
            public_uri: None,
            folder: new.folder,
            private: new.private,
            validator: None,
        });
        if new.named {
            self.named.push(id);
        }
        self.queue.push_back(id);
        let actions = self.start_next();
        if self.queue.contains(&id) {
            self.changed(id);
        }
        Ok((id, actions))
    }

    pub fn pause(&mut self, id: DownloadId) -> Result<Vec<Action>, DownloadError> {
        let previous = self.transition(
            id,
            "pause",
            &[DownloadState::Queued, DownloadState::Running],
            DownloadState::Paused,
        )?;
        self.changed(id);
        Ok(self.release(id, previous))
    }

    /// Queues a paused download again, behind those already waiting.
    pub fn resume(&mut self, id: DownloadId) -> Result<Vec<Action>, DownloadError> {
        self.requeue(id, "resume", DownloadState::Paused)
    }

    /// Queues a failed download again. It continues where it stopped if it can.
    pub fn retry(&mut self, id: DownloadId) -> Result<Vec<Action>, DownloadError> {
        self.requeue(id, "retry", DownloadState::Failed)
    }

    /// Gives up on an unfinished download and forgets it and its data.
    pub fn cancel(&mut self, id: DownloadId) -> Result<Vec<Action>, DownloadError> {
        self.forget(
            id,
            "cancel",
            &[
                DownloadState::Queued,
                DownloadState::Running,
                DownloadState::Paused,
                DownloadState::Failed,
            ],
        )
    }

    /// Takes a download that has ended off the list. Its data goes too, unless it was
    /// saved: that copy belongs to the user.
    pub fn remove(&mut self, id: DownloadId) -> Result<Vec<Action>, DownloadError> {
        self.forget(
            id,
            "be removed",
            &[DownloadState::Failed, DownloadState::Finished, DownloadState::Saved],
        )
    }

    /// The server answered.
    pub fn responded(
        &mut self,
        id: DownloadId,
        response: DownloadResponse,
    ) -> Result<(), DownloadError> {
        let named = self.named.contains(&id);
        self.update_running(id, "receive a response", |download| {
            if let Some(file_name) = response.file_name.filter(|_| !named) {
                download.file_name = file_name;
            }
            if response.mime.is_some() {
                download.mime = response.mime;
            }
            download.received = response.received;
            download.total = response.total;
            download.validator = response.validator;
        })
    }

    /// Each call can publish an event, so report a few times per second at most.
    pub fn progress(&mut self, id: DownloadId, received: u64) -> Result<(), DownloadError> {
        self.update_running(id, "make progress", |download| download.received = received)
    }

    pub fn failed(&mut self, id: DownloadId, error: String) -> Result<Vec<Action>, DownloadError> {
        self.transition(id, "fail", &[DownloadState::Running], DownloadState::Failed)?;
        self.find(id)?.error = Some(error);
        self.changed(id);
        Ok(self.start_next())
    }

    /// The whole file of `size` bytes arrived. That can happen just as the user
    /// pauses it.
    pub fn finished(&mut self, id: DownloadId, size: u64) -> Result<Vec<Action>, DownloadError> {
        self.transition(
            id,
            "finish",
            &[DownloadState::Running, DownloadState::Paused],
            DownloadState::Finished,
        )?;
        let download = self.find(id)?;
        download.received = size;
        download.total = Some(size);
        self.changed(id);
        Ok(self.start_next())
    }

    /// The app copied the file to the shared folder, so its own copy can go.
    pub fn saved(
        &mut self,
        id: DownloadId,
        public_uri: String,
    ) -> Result<Vec<Action>, DownloadError> {
        if self.find(id)?.state == DownloadState::Saved {
            // It got another name or place.
            self.find(id)?.public_uri = Some(public_uri);
            self.changed(id);
            return Ok(Vec::new());
        }
        self.transition(id, "be saved", &[DownloadState::Finished], DownloadState::Saved)?;
        let download = self.find(id)?;
        download.public_uri = Some(public_uri);
        let copy = download.part_path.clone();
        self.changed(id);
        Ok(vec![Action::DeleteFile(copy)])
    }

    fn requeue(
        &mut self,
        id: DownloadId,
        operation: &'static str,
        from: DownloadState,
    ) -> Result<Vec<Action>, DownloadError> {
        self.transition(id, operation, &[from], DownloadState::Queued)?;
        self.find(id)?.error = None;
        self.queue.push_back(id);
        let actions = self.start_next();
        if self.queue.contains(&id) {
            self.changed(id);
        }
        Ok(actions)
    }

    fn forget(
        &mut self,
        id: DownloadId,
        operation: &'static str,
        from: &[DownloadState],
    ) -> Result<Vec<Action>, DownloadError> {
        let index = self.position(id)?;
        self.check(id, operation, from)?;
        let download = self.downloads.remove(index);
        self.named.retain(|named| *named != id);
        self.bus.publish(BrowserEvent::DownloadRemoved(id));

        let mut actions = self.release(id, download.state);
        if download.state != DownloadState::Saved {
            // After a possible `Abort`, but before another download needs the space.
            let index = usize::from(download.state == DownloadState::Running);
            actions.insert(index, Action::DeleteFile(download.part_path));
        }
        Ok(actions)
    }

    /// Gives up the slot or the place in the queue that a download had.
    fn release(&mut self, id: DownloadId, previous: DownloadState) -> Vec<Action> {
        match previous {
            DownloadState::Running => {
                let mut actions = vec![Action::Abort(id)];
                actions.extend(self.start_next());
                actions
            }
            DownloadState::Queued => {
                self.queue.retain(|queued| *queued != id);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn start_next(&mut self) -> Vec<Action> {
        let is_running = |download: &&Download| download.state == DownloadState::Running;
        let running = self.downloads.iter().filter(is_running).count();
        let free = self.max_running.saturating_sub(running).min(self.queue.len());
        let next: Vec<DownloadId> = self.queue.drain(..free).collect();
        for id in &next {
            if let Ok(download) = self.find(*id) {
                download.state = DownloadState::Running;
                self.changed(*id);
            }
        }
        next.into_iter().map(Action::Start).collect()
    }

    /// Moves a download to `to` if it is in one of the states `from`, and returns the
    /// state it was in.
    fn transition(
        &mut self,
        id: DownloadId,
        operation: &'static str,
        from: &[DownloadState],
        to: DownloadState,
    ) -> Result<DownloadState, DownloadError> {
        let previous = self.check(id, operation, from)?;
        self.find(id)?.state = to;
        Ok(previous)
    }

    fn check(
        &self,
        id: DownloadId,
        operation: &'static str,
        allowed: &[DownloadState],
    ) -> Result<DownloadState, DownloadError> {
        let state = self.get(id).ok_or(DownloadError::Unknown(id))?.state;
        if allowed.contains(&state) {
            Ok(state)
        } else {
            Err(DownloadError::WrongState { id, state, operation })
        }
    }

    fn update_running(
        &mut self,
        id: DownloadId,
        operation: &'static str,
        change: impl FnOnce(&mut Download),
    ) -> Result<(), DownloadError> {
        self.check(id, operation, &[DownloadState::Running])?;
        let download = self.find(id)?;
        let before = download.clone();
        change(download);
        if *download != before {
            self.changed(id);
        }
        Ok(())
    }

    fn position(&self, id: DownloadId) -> Result<usize, DownloadError> {
        self.downloads
            .iter()
            .position(|download| download.id == id)
            .ok_or(DownloadError::Unknown(id))
    }

    fn find(&mut self, id: DownloadId) -> Result<&mut Download, DownloadError> {
        self.downloads
            .iter_mut()
            .find(|download| download.id == id)
            .ok_or(DownloadError::Unknown(id))
    }

    fn changed(&self, id: DownloadId) {
        self.bus.publish(BrowserEvent::DownloadChanged(id));
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::Receiver;

    use super::*;

    fn new(id: i64) -> NewDownload {
        NewDownload {
            id: Some(DownloadId(id)),
            url: Url::parse("https://example.com/file").unwrap(),
            file_name: "file".into(),
            named: false,
            mime: None,
            part_path: part(id),
            folder: None,
            private: false,
        }
    }

    fn part(id: i64) -> PathBuf {
        format!("/downloads/{id}.part").into()
    }

    /// Adds downloads 1 to `count`, of which the first three run.
    fn manager(count: i64) -> (DownloadManager, Receiver<BrowserEvent>) {
        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let mut manager = DownloadManager::new(bus);
        for id in 1..=count {
            let (_, actions) = manager.add(new(id)).unwrap();
            let expected = if id <= 3 { vec![start(id)] } else { vec![] };
            assert_eq!(actions, expected);
        }
        drain(&mut events);
        (manager, events)
    }

    fn drain(events: &mut Receiver<BrowserEvent>) -> Vec<BrowserEvent> {
        std::iter::from_fn(|| events.try_recv().ok()).collect()
    }

    fn start(id: i64) -> Action {
        Action::Start(DownloadId(id))
    }

    fn abort(id: i64) -> Action {
        Action::Abort(DownloadId(id))
    }

    fn state(manager: &DownloadManager, id: i64) -> DownloadState {
        manager.get(DownloadId(id)).unwrap().state
    }

    #[test]
    fn a_download_runs_until_it_is_saved() {
        let (mut manager, mut events) = manager(1);
        let id = DownloadId(1);
        let response = DownloadResponse {
            mime: Some("text/plain".into()),
            total: Some(10),
            validator: Some("\"tag\"".into()),
            ..Default::default()
        };
        manager.responded(id, response).unwrap();
        manager.progress(id, 8).unwrap();
        manager.progress(id, 8).unwrap();
        assert_eq!(drain(&mut events), vec![BrowserEvent::DownloadChanged(id); 2]);
        assert!(manager.finished(id, 10).unwrap().is_empty());
        let actions = manager.saved(id, "content://media/1".into()).unwrap();
        assert_eq!(actions, [Action::DeleteFile(part(1))]);

        let download = manager.get(id).unwrap();
        assert_eq!((download.state, download.received), (DownloadState::Saved, 10));
        assert_eq!((download.file_name.as_str(), download.total), ("file", Some(10)));
        assert_eq!(download.public_uri.as_deref(), Some("content://media/1"));
        manager.rename(id, "other".into()).unwrap();
        assert!(manager.saved(id, "content://media/2".into()).unwrap().is_empty());
        let moved = manager.get(id).unwrap();
        assert_eq!(moved.public_uri.as_deref(), Some("content://media/2"));
        assert_eq!((moved.state, moved.file_name.as_str()), (DownloadState::Saved, "other"));
        assert!(manager.remove(id).unwrap().is_empty(), "the user's copy stays");
        assert!(manager.downloads().is_empty());
        assert_eq!(drain(&mut events).last(), Some(&BrowserEvent::DownloadRemoved(id)));
    }

    #[test]
    fn a_name_that_the_user_chose_stays() {
        let (mut manager, _events) = manager(2);
        manager.add(NewDownload { named: true, file_name: "mine.pdf".into(), ..new(3) }).unwrap();
        manager.rename(DownloadId(1), "other.pdf".into()).unwrap();
        for id in 1..=3 {
            let response =
                DownloadResponse { file_name: Some("theirs.pdf".into()), ..Default::default() };
            manager.responded(DownloadId(id), response).unwrap();
        }
        let names: Vec<_> = manager.downloads().iter().map(|it| it.file_name.as_str()).collect();
        assert_eq!(names, ["other.pdf", "theirs.pdf", "mine.pdf"]);
        assert!(manager.rename(DownloadId(9), "x".into()).is_err());
    }

    #[test]
    fn the_user_can_allow_more_at_once() {
        let (mut manager, _events) = manager(6);
        assert_eq!(manager.set_max_running(5), [start(4), start(5)]);
        assert!(manager.set_max_running(1).is_empty());
        for id in 1..=4 {
            assert!(manager.finished(DownloadId(id), 1).unwrap().is_empty());
        }
        assert_eq!(manager.finished(DownloadId(5), 1).unwrap(), [start(6)]);
    }

    #[test]
    fn three_run_and_the_rest_wait_their_turn() {
        let (mut manager, _events) = manager(6);
        assert_eq!(state(&manager, 4), DownloadState::Queued);
        assert_eq!(manager.finished(DownloadId(2), 9).unwrap(), [start(4)]);
        assert_eq!(manager.failed(DownloadId(1), "offline".into()).unwrap(), [start(5)]);
        // A retry goes to the back of the queue.
        assert!(manager.retry(DownloadId(1)).unwrap().is_empty());
        assert_eq!(manager.get(DownloadId(1)).unwrap().error, None);
        assert_eq!(manager.pause(DownloadId(3)).unwrap(), [abort(3), start(6)]);
        assert_eq!(manager.pause(DownloadId(6)).unwrap(), [abort(6), start(1)]);
    }

    #[test]
    fn waiting_downloads_can_be_paused_or_cancelled() {
        let (mut manager, _events) = manager(6);
        assert!(manager.pause(DownloadId(4)).unwrap().is_empty());
        assert_eq!(manager.cancel(DownloadId(5)).unwrap(), [Action::DeleteFile(part(5))]);
        assert_eq!(manager.finished(DownloadId(1), 9).unwrap(), [start(6)]);
        assert!(manager.resume(DownloadId(4)).unwrap().is_empty());
        assert_eq!(state(&manager, 4), DownloadState::Queued);
        assert_eq!(manager.finished(DownloadId(2), 9).unwrap(), [start(4)]);
    }

    #[test]
    fn cancelling_stops_the_transfer_before_deleting_its_file() {
        let (mut manager, mut events) = manager(4);
        assert_eq!(
            manager.cancel(DownloadId(1)).unwrap(),
            [abort(1), Action::DeleteFile(part(1)), start(4)]
        );
        assert_eq!(
            drain(&mut events),
            [
                BrowserEvent::DownloadRemoved(DownloadId(1)),
                BrowserEvent::DownloadChanged(DownloadId(4)),
            ]
        );
        assert_eq!(manager.progress(DownloadId(1), 5), Err(DownloadError::Unknown(DownloadId(1))));
    }

    #[test]
    fn operations_are_refused_in_the_wrong_state() {
        let (mut manager, mut events) = manager(1);
        let id = DownloadId(1);
        assert!(manager.resume(id).is_err());
        assert!(manager.retry(id).is_err());
        assert!(manager.remove(id).is_err());
        assert!(manager.saved(id, String::new()).is_err());
        assert!(drain(&mut events).is_empty());

        assert_eq!(manager.pause(id).unwrap(), [abort(1)]);
        assert_eq!(
            manager.failed(id, "aborted".into()),
            Err(DownloadError::WrongState { id, state: DownloadState::Paused, operation: "fail" })
        );
        assert!(manager.pause(id).is_err());
        assert!(manager.progress(id, 1).is_err());
        assert!(manager.finished(id, 10).unwrap().is_empty(), "it was faster than the pause");
        assert!(manager.cancel(id).is_err());
        assert_eq!(manager.remove(id).unwrap(), [Action::DeleteFile(part(1))]);
    }

    #[test]
    fn a_restart_pauses_what_was_unfinished() {
        let (mut before, _events) = manager(5);
        assert_eq!(before.finished(DownloadId(1), 9).unwrap(), [start(4)]);
        before.progress(DownloadId(2), 7).unwrap();

        let (mut after, _events) = manager(0);
        after.restore(before.downloads().to_vec());
        after.restore(before.downloads().to_vec());
        assert_eq!(after.downloads().len(), 5);
        assert_eq!(state(&after, 1), DownloadState::Finished);
        assert_eq!(state(&after, 5), DownloadState::Paused);
        assert_eq!(after.resume(DownloadId(2)).unwrap(), [start(2)]);
        assert_eq!(after.get(DownloadId(2)).unwrap().received, 7);
        assert_eq!(after.add(new(2)).unwrap_err(), DownloadError::Duplicate(DownloadId(2)));
    }

    #[test]
    fn private_downloads_are_flagged_and_never_share_an_id_with_a_record() {
        let (mut manager, _events) = manager(1);
        let private = || NewDownload { id: None, private: true, ..new(0) };
        let (first, _) = manager.add(private()).unwrap();
        let (second, _) = manager.add(private()).unwrap();
        assert!(first != second && first.0 >= FIRST_UNRECORDED_ID);
        assert!(manager.get(first).unwrap().private);
        assert!(!manager.get(DownloadId(1)).unwrap().private);
    }

    #[test]
    fn a_page_cannot_queue_downloads_without_end() {
        let (mut manager, _events) = manager(3 + MAX_PENDING as i64);
        assert_eq!(manager.add(new(9999)).unwrap_err(), DownloadError::TooMany);
        manager.cancel(DownloadId(50)).unwrap();
        assert!(manager.add(new(9999)).is_ok());
    }
}
