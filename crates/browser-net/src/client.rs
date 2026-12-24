//! A small HTTPS client for the browser's own requests: DNS, filter lists and
//! downloads. Pages are loaded by the rendering engine, not by this.

use std::error::Error;
use std::io;
use std::sync::Arc;

use bytes::Bytes;
use http::header::{HeaderName, LOCATION};
use http::{HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Empty, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use thiserror::Error;
use url::Url;

use crate::resolver::{Lookup, Resolver, connector};

const MAX_REDIRECTS: usize = 10;

#[derive(Debug, Error)]
pub enum HttpError {
    #[error("{0}")]
    Connection(String),
    #[error("the secure connection failed: {0}")]
    Tls(String),
    #[error("the server answered {0}")]
    Status(StatusCode),
    #[error("the server redirected too often, or to an unusable address")]
    Redirect,
    #[error("the response is larger than expected")]
    TooLarge,
}

/// The same certificate authorities as for the pages Servo loads on Android.
/// `extra` adds more, which is only meant for tests.
pub(crate) fn trusted_roots(
    extra: impl IntoIterator<Item = rustls::pki_types::CertificateDer<'static>>,
) -> Result<rustls::RootCertStore, rustls::Error> {
    let mut roots =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for certificate in extra {
        roots.add(certificate)?;
    }
    Ok(roots)
}

/// Trusts [`trusted_roots`].
pub fn tls_config(
    extra: impl IntoIterator<Item = rustls::pki_types::CertificateDer<'static>>,
) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(trusted_roots(extra)?)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[derive(Clone)]
pub struct HttpClient(Client<HttpsConnector<HttpConnector<Lookup>>, Empty<Bytes>>);

impl HttpClient {
    pub(crate) fn new(connector: HttpConnector<Lookup>, tls: Arc<rustls::ClientConfig>) -> Self {
        let connector = HttpsConnectorBuilder::new()
            .with_tls_config((*tls).clone())
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .wrap_connector(connector);
        Self(Client::builder(TokioExecutor::new()).build(connector))
    }

    pub fn with_resolver(resolver: Resolver, tls: Arc<rustls::ClientConfig>) -> Self {
        Self::new(connector(Lookup::Resolver(resolver)), tls)
    }

    /// Follows redirects, but never from HTTPS to plain HTTP. Headers are only sent
    /// to the origin they were meant for.
    pub async fn get(
        &self,
        url: &Url,
        headers: impl IntoIterator<Item = (HeaderName, HeaderValue)>,
    ) -> Result<Response<Incoming>, HttpError> {
        self.get_with_address(url, headers).await.map(|(_, response)| response)
    }

    /// Like [`Self::get`], and also returns the address that answered in the end.
    pub(crate) async fn get_with_address(
        &self,
        url: &Url,
        headers: impl IntoIterator<Item = (HeaderName, HeaderValue)>,
    ) -> Result<(Url, Response<Incoming>), HttpError> {
        let mut headers: http::HeaderMap = headers.into_iter().collect();
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let uri: http::Uri = url.as_str().parse().map_err(|_| HttpError::Redirect)?;
            let mut request = Request::new(Empty::new());
            *request.method_mut() = Method::GET;
            *request.uri_mut() = uri;
            *request.headers_mut() = headers.clone();
            let response = self.0.request(request).await.map_err(|error| describe(&error))?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok((url, response));
            }
            let next = response
                .headers()
                .get(LOCATION)
                .and_then(|location| location.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .filter(|next| {
                    next.scheme() == "https" || (next.scheme() == "http" && url.scheme() == "http")
                })
                .ok_or(HttpError::Redirect)?;
            if next.origin() != url.origin() {
                headers.remove(http::header::COOKIE);
                headers.remove(http::header::AUTHORIZATION);
            }
            url = next;
        }
        Err(HttpError::Redirect)
    }
}

/// The innermost cause is the useful part of a connection error.
fn describe(error: &hyper_util::client::legacy::Error) -> HttpError {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message = cause.to_string();
        if is_tls(cause) {
            return HttpError::Tls(message);
        }
        source = cause.source();
    }
    HttpError::Connection(message)
}

/// Looks inside `io::Error`s, which skip themselves when asked for their source.
fn is_tls(mut error: &(dyn Error + 'static)) -> bool {
    while let Some(inner) = error.downcast_ref::<io::Error>().and_then(io::Error::get_ref) {
        error = inner;
    }
    error.is::<rustls::Error>()
}

pub(crate) async fn read_body(
    response: Response<Incoming>,
    limit: usize,
) -> Result<Bytes, HttpError> {
    match Limited::new(response.into_body(), limit).collect().await {
        Ok(body) => Ok(body.to_bytes()),
        Err(error) if error.is::<LengthLimitError>() => Err(HttpError::TooLarge),
        Err(error) => Err(HttpError::Connection(error.to_string())),
    }
}
