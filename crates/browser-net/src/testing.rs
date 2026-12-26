//! Local servers for tests, reached through the same code as real ones.

use std::convert::Infallible;
use std::future::Future;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use browser_core::DohMode;
use bytes::Bytes;
use http::{Request, Response};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use url::Url;

use crate::client::{HttpClient, tls_config};
use crate::doh::DohConfig;
use crate::resolver::Resolver;

/// Sends back whatever it receives. Returns its port on 127.0.0.1.
pub async fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    port
}

pub type Answer = Response<Full<Bytes>>;

async fn answer<S, F, Fut>(stream: S, handler: F)
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Fn(Request<Incoming>) -> Fut,
    Fut: Future<Output = Answer>,
{
    let service = service_fn(|request| {
        let response = handler(request);
        async move { Ok::<_, Infallible>(response.await) }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// Serves plain HTTP on 127.0.0.1.
pub async fn http_server<F, Fut>(handler: F) -> Url
where
    F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Answer> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap()).parse().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer(stream, handler.clone()));
        }
    });
    url
}

/// A client that resolves names with the system.
pub fn client() -> HttpClient {
    let tls = tls_config([]).unwrap();
    let config = DohConfig::new(DohMode::Off, crate::doh::QUAD9).unwrap();
    HttpClient::with_resolver(Resolver::new(config, tls.clone()), tls)
}

/// An HTTPS server for `localhost` with a certificate of its own.
pub struct TlsServer {
    pub port: u16,
    pub certificate: CertificateDer<'static>,
    task: JoinHandle<()>,
}

impl TlsServer {
    pub async fn start<F, Fut>(handler: F) -> Self
    where
        F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Answer> + Send + 'static,
    {
        let issued = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        Self::with_certificate(issued.cert.der().clone(), &issued.signing_key, handler).await
    }

    pub async fn with_certificate<F, Fut>(
        certificate: CertificateDer<'static>,
        key: &rcgen::KeyPair,
        handler: F,
    ) -> Self
    where
        F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Answer> + Send + 'static,
    {
        let key = PrivatePkcs8KeyDer::from(key.serialize_der());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.clone()], key.into())
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (acceptor, handler) = (acceptor.clone(), handler.clone());
                tokio::spawn(async move {
                    if let Ok(stream) = acceptor.accept(stream).await {
                        answer(stream, handler).await;
                    }
                });
            }
        });
        Self { port, certificate, task }
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// An RFC 8484 server that knows a fixed set of names.
pub struct DnsServer {
    server: TlsServer,
    queries: Arc<AtomicUsize>,
}

impl DnsServer {
    pub async fn start<const N: usize>(records: [(&'static str, &'static str); N]) -> Self {
        let records: Arc<Vec<(&str, IpAddr)>> = Arc::new(
            records.iter().map(|(name, address)| (*name, address.parse().unwrap())).collect(),
        );
        let queries = Arc::new(AtomicUsize::new(0));
        let counter = queries.clone();
        let server = TlsServer::start(move |request: Request<Incoming>| {
            counter.fetch_add(1, Ordering::Relaxed);
            let (_, query) = request
                .uri()
                .query()
                .and_then(|query| url::form_urlencoded::parse(query.as_bytes()).next())
                .unwrap();
            let body = respond(decode_base64url(&query), &records);
            async move { Response::new(Full::new(body.into())) }
        })
        .await;
        Self { server, queries }
    }

    pub fn config(&self, mode: DohMode) -> DohConfig {
        let endpoint = format!("https://localhost:{}/dns-query", self.server.port);
        DohConfig::new(mode, &endpoint).unwrap()
    }

    pub fn resolver(&self, mode: DohMode) -> Resolver {
        let tls = tls_config([self.server.certificate.clone()]).unwrap();
        Resolver::new(self.config(mode), tls)
    }

    pub fn queries(&self) -> usize {
        self.queries.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.server.task.abort();
    }
}

/// Turns a query into the response to it.
fn respond(mut message: Vec<u8>, records: &[(&str, IpAddr)]) -> Vec<u8> {
    let mut labels = Vec::new();
    let mut position = 12;
    while message[position] != 0 {
        let end = position + 1 + usize::from(message[position]);
        labels.push(String::from_utf8(message[position + 1..end].to_vec()).unwrap());
        position = end;
    }
    let name = labels.join(".");
    let wants_v6 = message[position + 2] == 28;
    let known = records.iter().any(|(known, _)| *known == name);
    message[2] = 0x81;
    message[3] = if known { 0x80 } else { 0x83 };
    for (_, address) in records.iter().filter(|(known, _)| *known == name) {
        let (kind, data) = match address {
            IpAddr::V4(v4) if !wants_v6 => (1, v4.octets().to_vec()),
            IpAddr::V6(v6) if wants_v6 => (28, v6.octets().to_vec()),
            _ => continue,
        };
        message[7] += 1;
        message.extend([0xc0, 12, 0, kind, 0, 1, 0, 0, 0, 60, 0, data.len() as u8]);
        message.extend(data);
    }
    message
}

fn decode_base64url(text: &str) -> Vec<u8> {
    let mut bits = 0u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    for character in text.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'-' => 62,
            _ => 63,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}
