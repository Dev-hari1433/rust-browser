//! The proxy between the rendering engine and the network.
//!
//! Servo 0.9.0 has no hook for name resolution, but it can send all connections
//! through an HTTP proxy, and then leaves looking up names to the proxy. So this
//! crate runs one inside the app: it understands `CONNECT` and nothing else, uses
//! the [`Resolver`], and passes encrypted bytes along without seeing inside.
//!
//! It listens on loopback, which every app on the phone can reach, so it demands
//! a random password that only the engine is told.

use std::fmt::Write as _;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hyper_util::client::legacy::connect::HttpConnector;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tower_service::Service;

use crate::doh::base64;
use crate::resolver::{Lookup, ResolveError, Resolver, connector};

const MAX_HEAD: usize = 8 * 1024;
const MAX_HEADERS: usize = 32;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Each connection costs two sockets; Android allows an app 1024 or more.
const MAX_CONNECTIONS: usize = 256;
const USER: &str = "browser";

/// A running proxy; dropping it stops accepting connections.
#[derive(Debug)]
pub struct ProxyServer {
    address: SocketAddr,
    password: String,
    task: JoinHandle<()>,
}

impl ProxyServer {
    /// Must be called within a Tokio runtime, which then also runs the proxy.
    pub async fn start(resolver: Resolver) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let mut password = String::with_capacity(32);
        for byte in random {
            let _ = write!(password, "{byte:02x}");
        }

        let credentials = base64(format!("{USER}:{password}").as_bytes());
        let expected = Arc::new(format!("Basic {credentials}"));
        let connector = connector(Lookup::Resolver(resolver));
        let task = tokio::spawn(accept(listener, connector, expected));
        Ok(Self { address, password, task })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// What to give the engine, including the password.
    pub fn uri(&self) -> String {
        format!("http://{USER}:{}@{}", self.password, self.address)
    }
}

impl Drop for ProxyServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn accept(listener: TcpListener, connector: HttpConnector<Lookup>, expected: Arc<String>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let client = match listener.accept().await {
            Ok((client, _)) => client,
            Err(error) => {
                // Typically out of file descriptors; give some time to be closed.
                tracing::warn!(%error, "the proxy could not accept a connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (connector, expected) = (connector.clone(), expected.clone());
        tokio::spawn(async move {
            // Errors here are resets and timeouts, which end the connection anyway.
            let _ = serve(client, connector, &expected).await;
            drop(slot);
        });
    }
}

async fn serve(
    mut client: TcpStream,
    mut connector: HttpConnector<Lookup>,
    expected: &str,
) -> io::Result<()> {
    client.set_nodelay(true)?;
    let mut buffer = Vec::with_capacity(1024);
    let request = tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut client, &mut buffer)).await??;
    let request = match request {
        Ok(request) if request.credentials.as_deref() == Some(expected) => request,
        Ok(_) => {
            return refuse(&mut client, "407 Proxy Authentication Required").await;
        }
        Err(status) => return refuse(&mut client, status).await,
    };
    let Ok(target) = format!("http://{}", request.authority).parse::<http::Uri>() else {
        return refuse(&mut client, "400 Bad Request").await;
    };

    let mut server = match connector.call(target).await {
        Ok(server) => server.into_inner(),
        Err(error) => {
            let rebinding = is_rebinding(&error);
            tracing::debug!(%error, rebinding, "could not connect");
            let status = if rebinding { "403 Forbidden" } else { "502 Bad Gateway" };
            return refuse(&mut client, status).await;
        }
    };
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
    if let Some(early) = buffer.get(request.length..).filter(|early| !early.is_empty()) {
        server.write_all(early).await?;
    }
    drop(buffer);
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

/// Finds a [`ResolveError::PrivateAddress`] inside the wrappers it travels in.
fn is_rebinding(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        // An `io::Error` skips itself when asked for its source.
        let inner = error
            .downcast_ref::<io::Error>()
            .and_then(|error| error.get_ref()?.downcast_ref::<ResolveError>())
            .or_else(|| error.downcast_ref::<ResolveError>());
        if let Some(inner) = inner {
            return matches!(inner, ResolveError::PrivateAddress(_));
        }
        next = error.source();
    }
    false
}

async fn refuse(client: &mut TcpStream, status: &str) -> io::Result<()> {
    let authenticate = if status.starts_with("407") {
        "Proxy-Authenticate: Basic realm=\"browser\"\r\n"
    } else {
        ""
    };
    let response = format!(
        "HTTP/1.1 {status}\r\n{authenticate}Content-Length: 0\r\nConnection: close\r\n\r\n"
    );
    client.write_all(response.as_bytes()).await?;
    client.shutdown().await
}

struct ConnectRequest {
    authority: String,
    credentials: Option<String>,
    /// Bytes the request took up in the buffer.
    length: usize,
}

/// Reads one request. The inner error is the status to refuse it with.
async fn read_head(
    client: &mut TcpStream,
    buffer: &mut Vec<u8>,
) -> io::Result<Result<ConnectRequest, &'static str>> {
    loop {
        if client.read_buf(buffer).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(buffer) {
            Ok(httparse::Status::Complete(length)) => {
                if request.method != Some("CONNECT") {
                    return Ok(Err("405 Method Not Allowed"));
                }
                let credentials = request
                    .headers
                    .iter()
                    .find(|header| header.name.eq_ignore_ascii_case("proxy-authorization"))
                    .and_then(|header| std::str::from_utf8(header.value).ok())
                    .map(str::to_owned);
                let authority = request.path.unwrap_or_default().to_owned();
                return Ok(Ok(ConnectRequest { authority, credentials, length }));
            }
            Ok(httparse::Status::Partial) if buffer.len() < MAX_HEAD => {}
            Ok(httparse::Status::Partial) => {
                return Ok(Err("431 Request Header Fields Too Large"));
            }
            Err(_) => return Ok(Err("400 Bad Request")),
        }
    }
}

#[cfg(test)]
mod tests {
    use browser_core::DohMode;

    use super::*;
    use crate::testing::{DnsServer, echo_server};

    /// Sends a request for `target` and returns the status line and the connection.
    async fn ask(proxy: &ProxyServer, target: &str, password: &str) -> (String, TcpStream) {
        let mut stream = TcpStream::connect(proxy.address()).await.unwrap();
        let credentials = base64(format!("{USER}:{password}").as_bytes());
        let request = format!(
            "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {credentials}\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        (head.lines().next().unwrap().to_owned(), stream)
    }

    #[tokio::test]
    async fn tunnels_to_an_address_found_over_https() {
        let port = echo_server().await;
        let dns = DnsServer::start([("site.test", "127.0.0.1")]).await;
        let resolver = dns.resolver(DohMode::Strict).treating_as_public([127, 0, 0, 1].into());
        let proxy = ProxyServer::start(resolver).await.unwrap();

        let (status, mut stream) = ask(&proxy, &format!("site.test:{port}"), &proxy.password).await;
        assert_eq!(status, "HTTP/1.1 200 Connection Established");
        stream.write_all(b"ping").await.unwrap();
        let mut answer = [0; 4];
        stream.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"ping");
        assert!(dns.queries() >= 2, "both address families are looked up");
    }

    #[tokio::test]
    async fn refuses_dns_rebinding() {
        let port = echo_server().await;
        let dns = DnsServer::start([
            ("rebind.test", "127.0.0.1"),
            ("router.test", "192.168.1.1"),
            ("disguised.test", "::ffff:127.0.0.1"),
        ])
        .await;
        for mode in [DohMode::Strict, DohMode::Opportunistic] {
            let proxy = ProxyServer::start(dns.resolver(mode)).await.unwrap();
            for host in ["rebind.test", "router.test", "disguised.test"] {
                let (status, _) = ask(&proxy, &format!("{host}:{port}"), &proxy.password).await;
                assert_eq!(status, "HTTP/1.1 403 Forbidden", "{host} with {mode:?}");
            }
        }
    }

    #[tokio::test]
    async fn local_servers_stay_reachable_by_their_own_names() {
        let port = echo_server().await;
        let dns = DnsServer::start([]).await;
        let proxy = ProxyServer::start(dns.resolver(DohMode::Strict)).await.unwrap();
        for host in ["localhost", "127.0.0.1"] {
            let (status, _) = ask(&proxy, &format!("{host}:{port}"), &proxy.password).await;
            assert_eq!(status, "HTTP/1.1 200 Connection Established", "{host}");
        }
        assert_eq!(dns.queries(), 0, "nobody else needs to know about these");
    }

    #[tokio::test]
    async fn is_of_no_use_to_other_apps() {
        let port = echo_server().await;
        let dns = DnsServer::start([]).await;
        let proxy = ProxyServer::start(dns.resolver(DohMode::Off)).await.unwrap();
        let target = format!("127.0.0.1:{port}");
        let (status, _) = ask(&proxy, &target, "guess").await;
        assert_eq!(status, "HTTP/1.1 407 Proxy Authentication Required");

        for (request, expected) in [
            (&b"GET http://example.com/ HTTP/1.1\r\n\r\n"[..], "405"),
            (b"\x16\x03\x01\x02\x00", "400"),
            (&[b'A'; MAX_HEAD + 1], "431"),
        ] {
            let mut stream = TcpStream::connect(proxy.address()).await.unwrap();
            stream.write_all(request).await.unwrap();
            let mut answer = vec![0; 12];
            stream.read_exact(&mut answer).await.unwrap();
            assert_eq!(answer, format!("HTTP/1.1 {expected}").as_bytes());
        }
    }

    #[tokio::test]
    async fn an_unreachable_server_is_reported() {
        let dns = DnsServer::start([]).await;
        let proxy = ProxyServer::start(dns.resolver(DohMode::Strict)).await.unwrap();
        let unused = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        for target in [unused.to_string(), "missing.test:443".to_owned()] {
            let (status, _) = ask(&proxy, &target, &proxy.password).await;
            assert_eq!(status, "HTTP/1.1 502 Bad Gateway", "{target}");
        }
    }
}
