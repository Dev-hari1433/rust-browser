//! Finds out where the way to a site ends: at the name, the server, the encryption or the
//! answer. The engine reports one error for all of these together.
//!
//! This makes a connection of its own, without cookies and for the front page only.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::{Host, Url};

use crate::resolver::Resolver;

const TIMEOUT: Duration = Duration::from_secs(10);
/// A few addresses are enough to tell a network that lacks IPv6 from a dead server.
const MAX_ADDRESSES: usize = 4;
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_HEAD: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckStage {
    /// Finding the addresses of the name.
    Dns,
    /// Reaching the server.
    Tcp,
    /// Encrypting, and checking who the server is.
    Tls,
    /// Getting an answer.
    Http,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckStep {
    pub stage: CheckStage,
    pub ok: bool,
    pub millis: u32,
    /// What was found, or what went wrong.
    pub details: String,
}

/// Goes all the way to an answer, or up to the first step that fails.
pub async fn check(
    url: &Url,
    resolver: &Resolver,
    tls: Arc<rustls::ClientConfig>,
) -> Vec<CheckStep> {
    let mut steps = Vec::new();
    let Some(host) = url.host() else { return steps };
    let port = url.port_or_known_default().unwrap_or(443);

    let name = host.to_string();
    let find = async {
        match &host {
            Host::Ipv4(address) => Ok(vec![IpAddr::from(*address)]),
            Host::Ipv6(address) => Ok(vec![IpAddr::from(*address)]),
            Host::Domain(name) => resolver.resolve(name).await.map_err(|error| error.to_string()),
        }
    };
    let list =
        |found: &Vec<IpAddr>| found.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let Some(addresses) = step(&mut steps, CheckStage::Dns, find, list).await else { return steps };

    let connect = connect(&addresses, port);
    let peer = |(_, address): &(TcpStream, SocketAddr)| address.to_string();
    let Some((stream, _)) = step(&mut steps, CheckStage::Tcp, connect, peer).await else {
        return steps;
    };

    if url.scheme() == "https" {
        let encrypt = async {
            let bare = name.trim_start_matches('[').trim_end_matches(']').to_owned();
            let server = ServerName::try_from(bare).map_err(|error| error.to_string())?;
            let mut config = (*tls).clone();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
            connector.connect(server, stream).await.map_err(|error| error.to_string())
        };
        let version = |stream: &tokio_rustls::client::TlsStream<TcpStream>| {
            let version = stream.get_ref().1.protocol_version();
            version
                .and_then(|version| version.as_str())
                .unwrap_or("unknown version")
                .replace('_', ".")
        };
        let Some(stream) = step(&mut steps, CheckStage::Tls, encrypt, version).await else {
            return steps;
        };
        step(&mut steps, CheckStage::Http, ask(stream, url), Clone::clone).await;
    } else {
        step(&mut steps, CheckStage::Http, ask(stream, url), Clone::clone).await;
    }
    steps
}

async fn step<T>(
    steps: &mut Vec<CheckStep>,
    stage: CheckStage,
    action: impl Future<Output = Result<T, String>>,
    describe: impl FnOnce(&T) -> String,
) -> Option<T> {
    let start = Instant::now();
    let result = tokio::time::timeout(TIMEOUT, action)
        .await
        .unwrap_or_else(|_| Err(format!("no answer within {} seconds", TIMEOUT.as_secs())));
    let millis = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
    let details = match &result {
        Ok(value) => describe(value),
        Err(error) => error.clone(),
    };
    // Some of this comes from the server.
    let details = details.chars().filter(|c| !c.is_control()).take(300).collect();
    steps.push(CheckStep { stage, ok: result.is_ok(), millis, details });
    result.ok()
}

async fn connect(addresses: &[IpAddr], port: u16) -> Result<(TcpStream, SocketAddr), String> {
    let mut problems = Vec::new();
    for address in addresses.iter().take(MAX_ADDRESSES) {
        let target = SocketAddr::new(*address, port);
        match tokio::time::timeout(ADDRESS_TIMEOUT, TcpStream::connect(target)).await {
            Ok(Ok(stream)) => return Ok((stream, target)),
            Ok(Err(error)) => problems.push(format!("{target}: {error}")),
            Err(_) => problems.push(format!("{target}: no answer")),
        }
    }
    Err(problems.join("; "))
}

/// Asks for the front page and returns the status, and where it leads to if anywhere.
async fn ask<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    url: &Url,
) -> Result<String, String> {
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.map_err(|error| error.to_string())?;
    let mut head = Vec::new();
    loop {
        let mut headers = [httparse::EMPTY_HEADER; 128];
        let mut response = httparse::Response::new(&mut headers);
        let complete = response.parse(&head).map_err(|error| format!("not HTTP: {error}"))?;
        if let (true, Some(code)) = (complete.is_complete(), response.code) {
            let reason = response.reason.unwrap_or_default();
            let target = response
                .headers
                .iter()
                .find(|header| header.name.eq_ignore_ascii_case("location"))
                .and_then(|header| url.join(std::str::from_utf8(header.value).ok()?).ok())
                .and_then(|target| Some(format!(", leads to {}", target.host_str()?)));
            return Ok(format!("{code} {reason}{}", target.unwrap_or_default()));
        }
        if head.len() > MAX_HEAD {
            return Err("the headers are too long".to_owned());
        }
        if stream.read_buf(&mut head).await.map_err(|error| error.to_string())? == 0 {
            return Err("the server closed the connection without an answer".to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use browser_core::DohMode;
    use http::Response;

    use super::*;
    use crate::doh::{DohConfig, QUAD9};
    use crate::testing::{TlsServer, echo_server, http_server};
    use crate::tls_config;

    async fn run(url: &str, tls: Arc<rustls::ClientConfig>) -> Vec<CheckStep> {
        let config = DohConfig::new(DohMode::Off, QUAD9).unwrap();
        let resolver = Resolver::new(config, tls.clone());
        check(&url.parse().unwrap(), &resolver, tls).await
    }

    fn stages(steps: &[CheckStep]) -> Vec<(CheckStage, bool)> {
        steps.iter().map(|step| (step.stage, step.ok)).collect()
    }

    #[tokio::test]
    async fn a_working_site_passes_every_step() {
        let server = TlsServer::start(|request| async move {
            assert_eq!(request.uri().path(), "/");
            assert_eq!(request.uri().query(), None);
            let target = "https://other.test/secret";
            Response::builder()
                .status(302)
                .header("Location", target)
                .body(Default::default())
                .unwrap()
        })
        .await;
        let tls = tls_config([server.certificate.clone()]).unwrap();
        let steps = run(&format!("https://localhost:{}/private?q=1", server.port), tls).await;
        use CheckStage::{Dns, Http, Tcp, Tls};
        assert_eq!(stages(&steps), [(Dns, true), (Tcp, true), (Tls, true), (Http, true)]);
        assert!(steps[0].details.contains("127.0.0.1"), "{steps:?}");
        assert_eq!(steps[2].details, "TLSv1.3");
        assert_eq!(steps[3].details, "302 Found, leads to other.test");
    }

    #[tokio::test]
    async fn plain_sites_skip_the_encryption() {
        let url = http_server(|_| async { Response::default() }).await;
        let steps = run(url.as_str(), tls_config([]).unwrap()).await;
        use CheckStage::{Dns, Http, Tcp};
        assert_eq!(stages(&steps), [(Dns, true), (Tcp, true), (Http, true)]);
        assert_eq!(steps[2].details, "200 OK");
    }

    #[tokio::test]
    async fn the_check_ends_where_the_way_does() {
        use CheckStage::{Dns, Http, Tcp, Tls};
        let tls = tls_config([]).unwrap();
        let steps = run("https://name.invalid/", tls.clone()).await;
        assert_eq!(stages(&steps), [(Dns, false)]);

        let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let steps = run(&format!("https://127.0.0.1:{port}/"), tls.clone()).await;
        assert_eq!(stages(&steps), [(Dns, true), (Tcp, false)]);
        assert!(steps[1].details.contains("refused"), "{steps:?}");

        // Its certificate is one that nobody vouches for.
        let server = TlsServer::start(|_| async { Response::default() }).await;
        let steps = run(&format!("https://localhost:{}/", server.port), tls.clone()).await;
        assert_eq!(stages(&steps), [(Dns, true), (Tcp, true), (Tls, false)]);
        assert!(steps[2].details.contains("certificate"), "{steps:?}");

        let port = echo_server().await;
        let steps = run(&format!("http://127.0.0.1:{port}/"), tls).await;
        assert_eq!(stages(&steps), [(Dns, true), (Tcp, true), (Http, false)]);
        assert!(steps[2].details.starts_with("not HTTP"), "{steps:?}");
    }
}
