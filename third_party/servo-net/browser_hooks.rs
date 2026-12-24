/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! What the browser needs from the network layer and Servo's embedding API does not
//! offer. Not part of Servo; see README.md.
//!
//! All of this is process-wide, because it goes around the embedding API instead of
//! through it. That is fine as only one Servo can run in a process.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use headers::{ContentType, HeaderMapExt};
use http::header::CONTENT_DISPOSITION;
use http::{HeaderMap, StatusCode};
use mime::Mime;
use net_traits::http_status::HttpStatus;
use net_traits::mime_classifier::{MediaType, MimeClassifier};
use net_traits::request::{Destination, Request, RequestMode};
use net_traits::response::Response;
use net_traits::{CookieSource, NetworkError, ResourceFetchTiming};
use parking_lot::RwLock;
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

use crate::fetch::cors_cache::CorsCache;
use crate::fetch::methods::{DoneChannel, FetchContext};
use crate::hsts::HstsList;
use crate::http_loader::HttpState;
use crate::resource_thread::AuthCache;

/// Hears about page loads that did not end in a page. Called on network threads.
pub trait Observer: Send + Sync {
    /// The response is a file to save. The load ends as if the server had answered
    /// "204 No Content", which leaves the current page where it is.
    fn download(&self, webview: WebViewId, url: &ServoUrl, headers: &HeaderMap);

    /// The page at `url` could not be loaded, and an error page takes its place.
    fn page_failed(&self, webview: WebViewId, url: &ServoUrl, certificate: bool);
}

static OBSERVER: RwLock<Option<Arc<dyn Observer>>> = RwLock::new(None);
static STATES: RwLock<Option<States>> = RwLock::new(None);

/// Webviews that do not use the global user agent. Few enough to search one by one.
static USER_AGENTS: RwLock<Vec<(WebViewId, String)>> = RwLock::new(Vec::new());

/// Sets the `User-Agent` header of one webview, or with `None` returns to the global one.
/// Must be valid in a header.
pub fn set_user_agent(webview: WebViewId, user_agent: Option<String>) {
    let mut user_agents = USER_AGENTS.write();
    user_agents.retain(|(id, _)| *id != webview);
    user_agents.extend(user_agent.map(|user_agent| (webview, user_agent)));
}

pub(crate) fn user_agent(webview: Option<WebViewId>) -> Option<String> {
    let webview = webview?;
    let user_agents = USER_AGENTS.read();
    let found = user_agents.iter().find(|(id, _)| *id == webview)?;
    Some(found.1.clone())
}

struct States {
    public: Weak<HttpState>,
    private: Weak<HttpState>,
}

pub fn set_observer(observer: Arc<dyn Observer>) {
    *OBSERVER.write() = Some(observer);
}

pub(crate) fn set_states(public: &Arc<HttpState>, private: &Arc<HttpState>) {
    *STATES.write() = Some(States {
        public: Arc::downgrade(public),
        private: Arc::downgrade(private),
    });
}

fn state(private: bool) -> Option<Arc<HttpState>> {
    let states = STATES.read();
    let states = states.as_ref()?;
    if private {
        states.private.upgrade()
    } else {
        states.public.upgrade()
    }
}

/// Forgets everything the private tabs' network state holds, all of it in memory only.
pub fn clear_private_data() {
    let Some(state) = state(true) else {
        return;
    };
    state.cookie_jar.write().clear_storage(None);
    state.http_cache.clear();
    *state.hsts_list.write() = HstsList::default();
    *state.auth_cache.write() = AuthCache::default();
    *state.cors_cache.write() = CorsCache::default();
    state.history_states.write().clear();
    state.override_manager.clear();
}

/// The value of the `Cookie` header that a request for `url` would carry.
pub fn cookies_for_url(url: &ServoUrl, private: bool) -> Option<String> {
    let state = state(private)?;
    let mut cookie_jar = state.cookie_jar.write();
    cookie_jar.remove_expired_cookies_for_url(url);
    cookie_jar.cookies_for_url(url, CookieSource::HTTP)
}

/// Whether the user chose to continue to this host in spite of its certificate.
pub fn has_certificate_override(host: &str, private: bool) -> bool {
    state(private).is_some_and(|state| state.override_manager.has_override(host))
}

/// Tells the observer how a page load ended, if not in a page, and replaces a response
/// that is a file by one that ends the navigation.
pub(crate) async fn inspect_page_load(
    request: &Request,
    response: Response,
    done_chan: &mut DoneChannel,
    context: &FetchContext,
) -> Response {
    let is_page = request.destination == Destination::Document;
    if request.mode != RequestMode::Navigate ||
        !(is_page || matches!(request.destination, Destination::IFrame | Destination::Frame))
    {
        return response;
    }
    let (Some(webview), Some(observer)) = (request.target_webview_id, OBSERVER.read().clone())
    else {
        return response;
    };

    if let Some(error) = response.get_network_error() {
        if is_page && *error != NetworkError::LoadCancelled {
            let certificate = matches!(error, NetworkError::SslValidation(..));
            observer.page_failed(webview, &request.current_url(), certificate);
            // Servo shows the error page under the address the navigation started with.
            if request.url() != request.current_url() {
                observer.page_failed(webview, &request.url(), certificate);
            }
        }
        return response;
    }

    let is_success = response
        .status
        .try_code()
        .is_some_and(|status| status.is_success() && status != StatusCode::NO_CONTENT);
    let url = request.current_url();
    if !is_success ||
        !matches!(url.scheme(), "http" | "https" | "data" | "blob") ||
        !is_file(&response.headers, is_page)
    {
        return response;
    }
    observer.download(webview, &url, &response.headers);

    // The body is of no use here: stop receiving it, and keep the cut-off copy from
    // being used by the cache.
    context.cancellation_listener.cancel();
    response.aborted.store(true, Ordering::Release);
    response
        .actual_response()
        .aborted
        .store(true, Ordering::Release);
    *done_chan = None;
    context
        .state
        .http_cache
        .update_awaiting_consumers(request, &response)
        .await;

    let mut nothing = Response::new(url, ResourceFetchTiming::new(request.timing_type()));
    nothing.url_list = response.url_list.clone();
    nothing.status = HttpStatus::from(StatusCode::NO_CONTENT);
    nothing
}

/// Whether a response is meant to be saved, or is of a type that cannot be shown.
/// Without a type, Servo finds out what it is from its first bytes.
fn is_file(headers: &HeaderMap, is_page: bool) -> bool {
    let is_attachment = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|value| value.as_bytes().split(|byte| *byte == b';').next())
        .is_some_and(|kind| kind.trim_ascii().eq_ignore_ascii_case(b"attachment"));
    if is_attachment {
        return true;
    }
    let Some(mime) = headers.typed_get::<ContentType>().map(Mime::from) else {
        return false;
    };
    match MimeClassifier::get_media_type(&mime) {
        // This build has no media decoders. In a frame, an advertisement would otherwise
        // turn into a download.
        Some(MediaType::AudioVideo) => is_page,
        Some(MediaType::Font) | None => true,
        Some(_) => false,
    }
}

