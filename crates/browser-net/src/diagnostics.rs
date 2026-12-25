//! A read-only view of the browser for developers, meant for `adb forward`.
//!
//! Listens on this device only and answers a single address, which contains a random
//! word: every app on the device can connect, but only the user can read that word.

use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;

/// Always the same if possible, so that a command can be used again.
const PORT: u16 = 9333;
const MAX_REQUEST: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 8;
const TIME: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct DiagnosticServer {
    listener: TcpListener,
    path: String,
    address: String,
}

impl DiagnosticServer {
    pub async fn bind() -> io::Result<Self> {
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?,
        };
        let mut random = [0; 16];
        getrandom::fill(&mut random)?;
        let word: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = format!("/{word}/diagnostics.json");
        let address = format!("http://{}{path}", listener.local_addr()?);
        Ok(Self { listener, path, address })
    }

    /// Where to find the answers.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Answers with whatever `report` returns, which should be JSON. Runs until dropped.
    pub async fn run<F, Fut>(self, report: F)
    where
        F: Fn() -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = String> + Send + 'static,
    {
        let mut connections = JoinSet::new();
        loop {
            while connections.len() >= MAX_CONNECTIONS {
                connections.join_next().await;
            }
            match self.listener.accept().await {
                Ok((stream, _)) => {
                    let (path, report) = (self.path.clone(), report.clone());
                    connections.spawn(async move {
                        let _ = timeout(TIME, answer(stream, &path, report)).await;
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "could not accept a diagnostic request");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            while connections.try_join_next().is_some() {}
        }
    }
}

async fn answer<F, Fut>(mut stream: TcpStream, path: &str, report: F) -> io::Result<()>
where
    F: Fn() -> Fut,
    Fut: Future<Output = String>,
{
    let mut request = Vec::new();
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST || stream.read_buf(&mut request).await? == 0 {
            return Ok(());
        }
    }
    let (status, body) = if is_allowed(&request, path) {
        ("200 OK", report().await)
    } else {
        ("404 Not Found", "{}".to_owned())
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

fn is_allowed(request: &[u8], path: &str) -> bool {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    if !parsed.parse(request).is_ok_and(|status| status.is_complete()) {
        return false;
    }
    // A website whose name leads to this device would send its own name.
    let is_local = parsed.headers.iter().any(|header| {
        let host = header.value.split(|byte| *byte == b':').next().unwrap_or_default();
        header.name.eq_ignore_ascii_case("host") && matches!(host, b"127.0.0.1" | b"localhost")
    });
    is_local && parsed.method == Some("GET") && parsed.path == Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn ask(port: u16, request: String) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn only_the_secret_address_answers() {
        let server = DiagnosticServer::bind().await.unwrap();
        let url = url::Url::parse(server.address()).unwrap();
        let (port, path) = (url.port().unwrap(), url.path().to_owned());
        let other = DiagnosticServer::bind().await.unwrap();
        assert_ne!(other.address(), server.address());
        let task = tokio::spawn(server.run(|| async { r#"{"tabs":1}"#.to_owned() }));

        let good = ask(port, format!("GET {path} HTTP/1.1\r\nHost: localhost:1\r\n\r\n")).await;
        assert!(good.starts_with("HTTP/1.1 200") && good.ends_with(r#"{"tabs":1}"#), "{good}");
        for request in [
            "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n".to_owned(),
            format!("GET {path} HTTP/1.1\r\nHost: evil.example\r\n\r\n"),
            format!("GET {path} HTTP/1.1\r\n\r\n"),
            format!("POST {path} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            "nonsense\r\n\r\n".to_owned(),
        ] {
            let answer = ask(port, request.clone()).await;
            assert!(answer.starts_with("HTTP/1.1 404"), "{request} got {answer}");
        }
        task.abort();
    }
}
