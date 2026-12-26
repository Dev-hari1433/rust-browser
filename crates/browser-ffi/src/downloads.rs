//! Runs downloads: carries out what [`DownloadManager`] decides.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use browser_core::{
    Action, Download, DownloadId, DownloadManager, DownloadResponse, DownloadState, EventBus,
    NewDownload, Url,
};
use browser_engine::{EngineCommand, EngineHandle};
use browser_net::download::{self, Event};
use browser_net::{Transfer, Validator};
use browser_storage::DownloadRecord;
use http::header::{COOKIE, REFERER};
use http::{HeaderName, HeaderValue};
use tokio::runtime::Handle;
use tokio::sync::{mpsc::WeakUnboundedSender, oneshot};
use tokio::task::JoinHandle;

use crate::controller::Input;
use crate::services::Services;
use crate::types::DownloadInfo;

/// Distinguishes the files of private downloads, which do not outlive the app.
const PRIVATE_PREFIX: &str = "private-";

#[derive(Debug)]
pub(crate) enum Report {
    Event(Event),
    Ended(Result<u64, String>),
}

pub(crate) struct Request {
    pub url: Url,
    pub file_name: Option<String>,
    /// The user chose the name.
    pub named: bool,
    /// Android's address of the folder that the user chose.
    pub folder: Option<String>,
    pub mime: Option<String>,
    /// The page with the link.
    pub page: Option<Url>,
    pub private: bool,
    /// The server's answer, if the engine already has it.
    pub body: Option<Body>,
}

impl Request {
    pub fn new(url: Url) -> Self {
        Self {
            url,
            file_name: None,
            named: false,
            folder: None,
            mime: None,
            page: None,
            private: false,
            body: None,
        }
    }

    pub fn suggested_name(&self) -> String {
        let guess = || download::file_name(None, &self.url, self.mime.as_deref());
        self.file_name.clone().unwrap_or_else(guess)
    }
}

/// An answer that the engine keeps until it is told what to do with it.
#[derive(Debug)]
pub(crate) struct Body {
    pub id: u64,
    pub total: Option<u64>,
    pub tag: Option<String>,
}

pub(crate) struct Downloads {
    manager: DownloadManager,
    services: Arc<Services>,
    engine: EngineHandle,
    network: Handle,
    inputs: WeakUnboundedSender<Input>,
    directory: PathBuf,
    next_id: i64,
    next_private_file: u32,
    /// For downloads that have not been started since the app was.
    referrers: HashMap<DownloadId, HeaderValue>,
    tasks: HashMap<DownloadId, JoinHandle<()>>,
    /// Answers of the engine that wait to be written, or are being written.
    bodies: HashMap<DownloadId, Body>,
    created_at: HashMap<DownloadId, i64>,
    /// Counts the starts of each download. What an earlier attempt still reports, such as that
    /// its connection was closed, says nothing about the one that runs now.
    attempts: HashMap<DownloadId, u64>,
}

impl Downloads {
    pub fn new(
        bus: EventBus,
        services: Arc<Services>,
        engine: EngineHandle,
        network: Handle,
        inputs: WeakUnboundedSender<Input>,
        directory: PathBuf,
    ) -> Self {
        let mut downloads = Self {
            manager: DownloadManager::new(bus),
            services,
            engine,
            network,
            inputs,
            directory,
            next_id: 1,
            next_private_file: 1,
            referrers: HashMap::new(),
            tasks: HashMap::new(),
            bodies: HashMap::new(),
            created_at: HashMap::new(),
            attempts: HashMap::new(),
        };
        let parallel = downloads.services.config().parallel_downloads;
        // Nothing waits yet that this could start.
        let _ = downloads.manager.set_max_running(parallel as usize);
        downloads.restore();
        downloads
    }

    pub fn all(&self) -> &[Download] {
        self.manager.downloads()
    }

    pub fn infos(&self) -> Vec<DownloadInfo> {
        let created_at = |id| self.created_at.get(&id).copied().unwrap_or_default();
        self.all().iter().map(|it| DownloadInfo::new(it, created_at(it.id))).collect()
    }

    pub async fn set_parallel(&mut self, count: u32) {
        let actions = self.manager.set_max_running(count as usize);
        self.perform(actions).await;
    }

    /// For a file that is saved already, the caller has to do the same on the device.
    pub fn rename(&mut self, id: DownloadId, name: &str) {
        let Some(name) = download::chosen_name(name) else { return };
        match self.manager.rename(id, name) {
            Ok(()) => self.record(id),
            Err(error) => tracing::debug!(%error, "could not rename a download"),
        }
    }

    /// Lets go of a download that the user does not want after all.
    pub fn refuse(&self, request: Request) {
        if let Some(body) = request.body {
            let _ = self.engine.send(EngineCommand::DropBody(body.id));
        }
    }

    fn restore(&mut self) {
        let records = self.services.storage.downloads().unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the list of downloads");
            Vec::new()
        });
        self.next_id = records.iter().map(|record| record.id).max().unwrap_or(0) + 1;
        self.created_at =
            records.iter().map(|record| (DownloadId(record.id), record.created_at)).collect();
        self.manager.restore(records.into_iter().filter_map(from_record));
        if let Err(error) = delete_strays(&self.directory, self.manager.downloads())
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not clean up after old downloads");
        }
    }

    /// Returns the name of the file, for a message to the user.
    pub async fn add(&mut self, request: Request) -> Result<String, String> {
        let body = request.body.as_ref().map(|body| body.id);
        let added = self.try_add(request).await;
        if let (Err(_), Some(body)) = (&added, body) {
            // Otherwise its connection stays open for nobody.
            let _ = self.engine.send(EngineCommand::DropBody(body));
        }
        added
    }

    async fn try_add(&mut self, request: Request) -> Result<String, String> {
        // What a page made itself has no other address, but the engine has the data.
        if request.body.is_none() && !matches!(request.url.scheme(), "http" | "https") {
            return Err("Only files from the web can be downloaded.".to_owned());
        }
        fs::create_dir_all(&self.directory).map_err(|error| error.to_string())?;
        let (id, file) = if request.private {
            self.next_private_file += 1;
            (None, format!("{PRIVATE_PREFIX}{}", self.next_private_file))
        } else {
            self.next_id += 1;
            let id = self.next_id - 1;
            (Some(DownloadId(id)), id.to_string())
        };
        let file_name = request.suggested_name();
        let referrer = request.page.and_then(|page| referrer(&page, &request.url));
        let (id, actions) = self
            .manager
            .add(NewDownload {
                id,
                url: request.url,
                file_name: file_name.clone(),
                named: request.named,
                folder: request.folder,
                mime: request.mime,
                part_path: self.directory.join(file),
                private: request.private,
            })
            .map_err(|error| error.to_string())?;
        self.created_at.insert(id, now());
        if let Some(referrer) = referrer {
            self.referrers.insert(id, referrer);
        }
        if let Some(body) = request.body {
            self.bodies.insert(id, body);
        }
        self.record(id);
        self.perform(actions).await;
        Ok(file_name)
    }

    pub async fn pause(&mut self, id: DownloadId) {
        let actions = self.manager.pause(id);
        self.follow(id, actions).await;
    }

    /// Continues a download that was paused or that failed.
    pub async fn resume(&mut self, id: DownloadId) {
        let failed = self.manager.get(id).is_some_and(|it| it.state == DownloadState::Failed);
        let actions = if failed { self.manager.retry(id) } else { self.manager.resume(id) };
        self.follow(id, actions).await;
    }

    /// Takes a download off the list, whatever its state. A saved file stays.
    pub async fn remove(&mut self, id: DownloadId) {
        let actions = self.manager.cancel(id).or_else(|_| self.manager.remove(id));
        self.referrers.remove(&id);
        self.created_at.remove(&id);
        self.attempts.remove(&id);
        if let Err(error) = self.services.storage.delete_download(id.0) {
            tracing::error!(%error, "could not delete a download");
        }
        self.follow(id, actions).await;
    }

    pub async fn saved(&mut self, id: DownloadId, public_uri: String) {
        let actions = self.manager.saved(id, public_uri);
        self.follow(id, actions).await;
    }

    /// The engine has written this much of an answer.
    pub fn received(&mut self, body: u64, bytes: u64) {
        let download = self.bodies.iter().find(|(_, known)| known.id == body).map(|(id, _)| *id);
        if let Some(id) = download
            && let Err(error) = self.manager.progress(id, bytes)
        {
            tracing::debug!(%error, "ignored late progress");
        }
    }

    pub async fn report(&mut self, id: DownloadId, attempt: u64, report: Report) {
        if self.attempts.get(&id) != Some(&attempt) {
            tracing::debug!("ignored a report of an earlier attempt");
            return;
        }
        if matches!(report, Report::Ended(_)) {
            self.bodies.remove(&id);
        }
        let actions = match report {
            Report::Event(Event::Progress { received, .. }) => {
                // Not recorded: the size of the file tells after a restart.
                if let Err(error) = self.manager.progress(id, received) {
                    tracing::debug!(%error, "ignored late progress");
                }
                return;
            }
            Report::Event(Event::Started(started)) => {
                let response = DownloadResponse {
                    file_name: Some(started.file_name),
                    mime: started.mime,
                    received: started.resumed_at,
                    total: started.total,
                    validator: started
                        .validator
                        .and_then(|validator| serde_json::to_string(&validator).ok()),
                };
                self.manager.responded(id, response).map(|()| Vec::new())
            }
            Report::Ended(Ok(size)) => self.manager.finished(id, size),
            Report::Ended(Err(reason)) => self.manager.failed(id, reason),
        };
        self.follow(id, actions).await;
    }

    /// Forgets the private downloads, except for files still being saved.
    pub async fn end_private_session(&mut self) {
        let done: Vec<_> = self
            .all()
            .iter()
            .filter(|download| download.private && download.state != DownloadState::Finished)
            .map(|download| download.id)
            .collect();
        for id in done {
            self.remove(id).await;
        }
    }

    async fn follow(
        &mut self,
        id: DownloadId,
        actions: Result<Vec<Action>, browser_core::DownloadError>,
    ) {
        match actions {
            Ok(actions) => {
                self.record(id);
                self.perform(actions).await;
            }
            // Normal when the user and the network act at the same time.
            Err(error) => tracing::debug!(%error, "ignored a download request"),
        }
    }

    async fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Start(id) => self.start(id),
                Action::Abort(id) => {
                    if let Some(body) = self.bodies.remove(&id) {
                        let _ = self.engine.send(EngineCommand::DropBody(body.id));
                    }
                    if let Some(task) = self.tasks.remove(&id) {
                        task.abort();
                        // The file is only free once the task has really ended.
                        let _ = task.await;
                    }
                }
                Action::DeleteFile(path) => {
                    if let Err(error) = fs::remove_file(path)
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        tracing::warn!(%error, "could not delete a download's file");
                    }
                }
            }
        }
    }

    fn start(&mut self, id: DownloadId) {
        let Some(download) = self.manager.get(id) else { return };
        let attempt = self.attempts.get(&id).map_or(1, |last| last + 1);
        self.attempts.insert(id, attempt);
        let inputs = self.inputs.clone();
        let report = move |report| {
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::Download(id, attempt, report));
            }
        };
        if let Some(body) = self.bodies.get(&id) {
            let response = DownloadResponse {
                file_name: None,
                mime: None,
                received: 0,
                total: body.total,
                validator: body
                    .tag
                    .as_ref()
                    .and_then(|tag| serde_json::to_string(&Validator::from_tag(tag)?).ok()),
            };
            let (body, path) = (body.id, download.part_path.to_string_lossy().into_owned());
            if let Err(error) = self.manager.responded(id, response) {
                tracing::debug!(%error, "could not start with the answer of the engine");
            }
            let reply = Box::new(move |result: Result<u64, browser_engine::EngineError>| {
                report(Report::Ended(result.map_err(|error| error.to_string())));
            });
            let _ = self.engine.send(EngineCommand::SaveBody { body, path, reply });
            return;
        }
        let mut transfer = Transfer {
            url: download.url.clone(),
            headers: Vec::new(),
            part: download.part_path.clone(),
            validator: download
                .validator
                .as_deref()
                .and_then(|validator| serde_json::from_str::<Validator>(validator).ok()),
        };
        transfer.headers.extend(self.referrers.get(&id).map(|value| (REFERER, value.clone())));
        let private = download.private;
        let (client, engine) = (self.services.client.clone(), self.engine.clone());
        let task = self.network.spawn(async move {
            transfer.headers.extend(cookies(&engine, transfer.url.clone(), private).await);
            let result =
                download::fetch(&client, &transfer, |event| report(Report::Event(event))).await;
            report(Report::Ended(result.map_err(|error| error.to_string())));
        });
        self.tasks.insert(id, task);
    }

    fn record(&self, id: DownloadId) {
        let Some(download) = self.manager.get(id).filter(|download| !download.private) else {
            return;
        };
        let created_at = self.created_at.get(&id).copied().unwrap_or_default();
        if let Err(error) = self.services.storage.save_download(&to_record(download, created_at)) {
            tracing::error!(%error, "could not record a download");
        }
    }
}

async fn cookies(
    engine: &EngineHandle,
    url: Url,
    private: bool,
) -> Option<(HeaderName, HeaderValue)> {
    let (sender, receiver) = oneshot::channel();
    let reply = Box::new(move |cookies| drop(sender.send(cookies)));
    engine.send(EngineCommand::Cookies { url, private, reply }).ok()?;
    let cookies = receiver.await.ok()?.ok()??;
    let mut value = HeaderValue::from_str(&cookies).ok()?;
    value.set_sensitive(true);
    Some((COOKIE, value))
}

/// Tells the server which site the link was on, as browsers do by default: the address
/// of the page stays on its own site, and nothing goes from HTTPS to HTTP.
fn referrer(page: &Url, target: &Url) -> Option<HeaderValue> {
    if !matches!(page.scheme(), "http" | "https")
        || (page.scheme() == "https" && target.scheme() != "https")
    {
        return None;
    }
    let mut referrer = page.clone();
    referrer.set_fragment(None);
    let _ = referrer.set_username("");
    let _ = referrer.set_password(None);
    if page.origin() != target.origin() {
        referrer.set_path("/");
        referrer.set_query(None);
    }
    HeaderValue::from_str(referrer.as_str()).ok()
}

fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

const STATES: [(DownloadState, &str); 6] = [
    (DownloadState::Queued, "queued"),
    (DownloadState::Running, "running"),
    (DownloadState::Paused, "paused"),
    (DownloadState::Failed, "failed"),
    (DownloadState::Finished, "finished"),
    (DownloadState::Saved, "saved"),
];

fn to_record(download: &Download, created_at: i64) -> DownloadRecord {
    let name = STATES.iter().find(|(state, _)| *state == download.state).map(|(_, name)| *name);
    DownloadRecord {
        id: download.id.0,
        url: download.url.to_string(),
        file_name: download.file_name.clone(),
        mime: download.mime.clone(),
        total: download.total,
        received: download.received,
        state: name.unwrap_or("failed").to_owned(),
        validator: download.validator.clone(),
        part_path: download.part_path.to_string_lossy().into_owned(),
        public_uri: download.public_uri.clone(),
        folder: download.folder.clone(),
        created_at,
    }
}

fn from_record(record: DownloadRecord) -> Option<Download> {
    let state = STATES.iter().find(|(_, name)| *name == record.state).map(|(state, _)| *state)?;
    let part_path = PathBuf::from(record.part_path);
    let received = match state {
        DownloadState::Saved => record.received,
        _ => fs::metadata(&part_path).map_or(0, |file| file.len()),
    };
    Some(Download {
        id: DownloadId(record.id),
        url: Url::parse(&record.url).ok()?,
        file_name: record.file_name,
        mime: record.mime,
        received,
        total: record.total,
        state,
        error: None,
        part_path,
        public_uri: record.public_uri,
        folder: record.folder,
        private: false,
        validator: record.validator,
    })
}

/// Deletes the files that belong to no download, such as those of private tabs.
fn delete_strays(directory: &Path, downloads: &[Download]) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if !downloads.iter().any(|download| download.part_path == path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn referrers_reveal_no_more_than_needed() {
        let url = |text: &str| Url::parse(text).unwrap();
        let page = url("https://u:p@a.test/x?q=1#top");
        let sent = |target: &str| referrer(&page, &url(target));
        assert_eq!(sent("https://a.test/file").unwrap(), "https://a.test/x?q=1");
        assert_eq!(sent("https://b.test/file").unwrap(), "https://a.test/");
        assert_eq!(sent("http://a.test/file"), None);
        assert_eq!(referrer(&url("about:blank"), &page), None);
    }
}
