//! Name resolution for every connection the browser makes.
//!
//! Lookups follow the user's DNS-over-HTTPS setting, which can change at any time.
//! Whatever the source of an answer, a public name is never allowed to point into
//! the local network: that is how DNS rebinding attacks reach routers and phones.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use browser_core::DohMode;
use http::header::ACCEPT;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use thiserror::Error;
use tower_service::Service;

use crate::client::{HttpClient, HttpError};
use crate::doh::{Answer, DohConfig, DohError, RecordType, decode_response};
use crate::request::{is_local_name, is_localhost, is_private_address};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE: usize = 64 * 1024;
const MAX_CACHED: usize = 1024;
/// Very short lifetimes would repeat lookups while a single page loads.
const MIN_LIFETIME: Duration = Duration::from_secs(30);
const MAX_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// The system does not say how long its answers stay valid.
const SYSTEM_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Error)]
pub enum ResolveError {
    #[error("{0} was not found")]
    NotFound(String),
    #[error("{0} points to an address on the local network")]
    PrivateAddress(String),
    #[error("the private DNS server could not look up {host}: {reason}")]
    Doh { host: String, reason: String },
    #[error("the system could not look up {host}: {reason}")]
    System { host: String, reason: String },
}

struct Cached {
    addresses: Vec<IpAddr>,
    expires: Instant,
}

struct State {
    config: DohConfig,
    /// Speaks to the endpoint in `config`; `None` when the mode is off.
    client: Option<HttpClient>,
    /// Counts configuration changes, so that a lookup started before one cannot
    /// leave its answer in the cache afterwards.
    generation: u64,
}

struct Inner {
    state: RwLock<State>,
    cache: Mutex<HashMap<String, Cached>>,
    tls: Arc<rustls::ClientConfig>,
    #[cfg(test)]
    treated_as_public: Vec<IpAddr>,
}

/// Cheap to clone; all clones share one cache and one configuration.
#[derive(Clone)]
pub struct Resolver(Arc<Inner>);

impl Resolver {
    pub fn new(config: DohConfig, tls: Arc<rustls::ClientConfig>) -> Self {
        let state = RwLock::new(State::new(config, &tls, 0));
        Self(Arc::new(Inner {
            state,
            cache: Mutex::default(),
            tls,
            #[cfg(test)]
            treated_as_public: Vec::new(),
        }))
    }

    #[cfg(test)]
    pub(crate) fn treating_as_public(self, address: IpAddr) -> Self {
        let mut inner = Arc::into_inner(self.0).expect("not cloned yet");
        inner.treated_as_public.push(address);
        Self(Arc::new(inner))
    }

    /// Applies to every lookup from now on.
    pub fn configure(&self, config: DohConfig) {
        let mut state = self.0.state.write().unwrap_or_else(PoisonError::into_inner);
        if state.config == config {
            return;
        }
        *state = State::new(config, &self.0.tls, state.generation + 1);
        drop(state);
        // Answers obtained the old way may be ones the user no longer trusts.
        self.cache().clear();
    }

    /// Resolves a host name. Never returns an empty list.
    pub async fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, ResolveError> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        // RFC 6761: never ask anybody about these.
        if is_localhost(&host) {
            return Ok(vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]);
        }
        if let Some(addresses) = self.cached(&host) {
            return Ok(addresses);
        }

        let (config, client, generation) = {
            let state = self.0.state.read().unwrap_or_else(PoisonError::into_inner);
            (state.config.clone(), state.client.clone(), state.generation)
        };
        let answer = match client {
            None => system(&host).await,
            Some(client) => match over_https(&client, &config, &host).await {
                // Local names mean nothing to a public server.
                Err(_) if config.mode == DohMode::Opportunistic && is_local_name(&host) => {
                    system(&host).await
                }
                Err(ResolveError::Doh { reason, .. }) if config.mode == DohMode::Opportunistic => {
                    tracing::debug!(reason, "falling back to the system resolver");
                    system(&host).await
                }
                answer => answer,
            },
        };
        let (mut addresses, lifetime) = answer?;

        if !is_local_name(&host) {
            addresses.retain(|address| !self.is_forbidden(*address));
            if addresses.is_empty() {
                tracing::warn!("refused a public name that points into the local network");
                return Err(ResolveError::PrivateAddress(host));
            }
        }
        self.store(host, &addresses, lifetime, generation);
        Ok(addresses)
    }

    fn is_forbidden(&self, address: IpAddr) -> bool {
        #[cfg(test)]
        if self.0.treated_as_public.contains(&address) {
            return false;
        }
        is_private_address(address)
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, HashMap<String, Cached>> {
        self.0.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cached(&self, host: &str) -> Option<Vec<IpAddr>> {
        let cache = self.cache();
        let entry = cache.get(host)?;
        (entry.expires > Instant::now()).then(|| entry.addresses.clone())
    }

    fn store(&self, host: String, addresses: &[IpAddr], lifetime: Duration, generation: u64) {
        let state = self.0.state.read().unwrap_or_else(PoisonError::into_inner);
        if state.generation != generation {
            return;
        }
        let now = Instant::now();
        let mut cache = self.cache();
        if cache.len() >= MAX_CACHED {
            cache.retain(|_, entry| entry.expires > now);
            if cache.len() >= MAX_CACHED {
                cache.clear();
            }
        }
        let expires = now + lifetime.clamp(MIN_LIFETIME, MAX_LIFETIME);
        cache.insert(host, Cached { addresses: addresses.to_vec(), expires });
    }

    /// Forgets all answers, for example because the phone changed networks.
    pub fn clear_cache(&self) {
        self.cache().clear();
    }
}

impl State {
    fn new(config: DohConfig, tls: &Arc<rustls::ClientConfig>, generation: u64) -> Self {
        let client = (config.mode != DohMode::Off).then(|| {
            HttpClient::new(connector(Lookup::Endpoint(config.known_addresses())), tls.clone())
        });
        Self { config, client, generation }
    }
}

async fn system(host: &str) -> Result<(Vec<IpAddr>, Duration), ResolveError> {
    let failed = |reason: String| ResolveError::System { host: host.to_owned(), reason };
    let found = tokio::time::timeout(LOOKUP_TIMEOUT * 2, tokio::net::lookup_host((host, 0)))
        .await
        .map_err(|_| failed("timed out".into()))?
        .map_err(|error| failed(error.to_string()))?;
    let addresses: Vec<_> = found.map(|address| address.ip()).collect();
    if addresses.is_empty() {
        return Err(ResolveError::NotFound(host.to_owned()));
    }
    Ok((addresses, SYSTEM_LIFETIME))
}

async fn over_https(
    client: &HttpClient,
    config: &DohConfig,
    host: &str,
) -> Result<(Vec<IpAddr>, Duration), ResolveError> {
    let (v6, v4) = tokio::join!(
        query(client, config, host, RecordType::Aaaa),
        query(client, config, host, RecordType::A),
    );
    let answers: Vec<Answer> = match (v6, v4) {
        // One address family is enough to connect.
        (Ok(v6), Ok(v4)) => v6.into_iter().chain(v4).collect(),
        (Ok(answers), Err(_)) | (Err(_), Ok(answers)) if !answers.is_empty() => answers,
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let lifetime = answers.iter().map(|answer| answer.ttl).min();
    match lifetime {
        Some(ttl) => Ok((answers.into_iter().map(|answer| answer.address).collect(), ttl)),
        None => Err(ResolveError::NotFound(host.to_owned())),
    }
}

async fn query(
    client: &HttpClient,
    config: &DohConfig,
    host: &str,
    record: RecordType,
) -> Result<Vec<Answer>, ResolveError> {
    const NAME_DOES_NOT_EXIST: u8 = 3;
    let failed = |reason: String| ResolveError::Doh { host: host.to_owned(), reason };

    let url = config.query_url(host, record).map_err(|error| failed(error.to_string()))?;
    let accept = http::HeaderValue::from_static("application/dns-message");
    let exchange = async {
        let response = client.get(&url, [(ACCEPT, accept)]).await?;
        if !response.status().is_success() {
            return Err(HttpError::Status(response.status()));
        }
        crate::client::read_body(response, MAX_RESPONSE).await
    };
    let body = tokio::time::timeout(LOOKUP_TIMEOUT, exchange)
        .await
        .map_err(|_| failed("timed out".into()))?
        .map_err(|error| failed(error.to_string()))?;
    match decode_response(&body) {
        Ok(answers) => Ok(answers),
        Err(DohError::ServerError(NAME_DOES_NOT_EXIST)) => {
            Err(ResolveError::NotFound(host.to_owned()))
        }
        Err(error) => Err(failed(error.to_string())),
    }
}

/// How a connector turns names into addresses.
#[derive(Clone)]
pub(crate) enum Lookup {
    Resolver(Resolver),
    /// For the DNS-over-HTTPS endpoint itself, which cannot be asked where it is.
    /// Falls back to the system if its addresses are not known in advance.
    Endpoint(Vec<IpAddr>),
}

impl Service<Name> for Lookup {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let lookup = self.clone();
        Box::pin(async move {
            let addresses = match lookup {
                Self::Resolver(resolver) => resolver.resolve(name.as_str()).await,
                Self::Endpoint(known) if !known.is_empty() => Ok(known),
                Self::Endpoint(_) => system(name.as_str()).await.map(|(found, _)| found),
            };
            let addresses = addresses.map_err(io::Error::other)?;
            let addresses: Vec<_> =
                addresses.into_iter().map(|address| SocketAddr::new(address, 0)).collect();
            Ok(addresses.into_iter())
        })
    }
}

/// Opens TCP connections, racing IPv6 against IPv4 (RFC 8305).
pub(crate) fn connector(lookup: Lookup) -> HttpConnector<Lookup> {
    let mut connector = HttpConnector::new_with_resolver(lookup);
    connector.enforce_http(false);
    connector.set_nodelay(true);
    connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
    connector
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::DnsServer;

    #[tokio::test]
    async fn answers_are_cached_until_the_configuration_changes() {
        let dns = DnsServer::start([("site.test", "93.184.216.34")]).await;
        let resolver = dns.resolver(DohMode::Strict);
        let expected: Vec<IpAddr> = vec!["93.184.216.34".parse().unwrap()];
        assert_eq!(resolver.resolve("site.test").await.unwrap(), expected);
        assert_eq!(resolver.resolve("SITE.test.").await.unwrap(), expected);
        assert_eq!(dns.queries(), 2, "one per address family");

        resolver.configure(dns.config(DohMode::Opportunistic));
        assert_eq!(resolver.resolve("site.test").await.unwrap(), expected);
        assert_eq!(dns.queries(), 4);
    }

    #[tokio::test]
    async fn private_addresses_are_dropped_from_mixed_answers() {
        let dns =
            DnsServer::start([("site.test", "10.0.0.1"), ("site.test", "93.184.216.34")]).await;
        let found = dns.resolver(DohMode::Strict).resolve("site.test").await.unwrap();
        assert_eq!(found, [IpAddr::from([93, 184, 216, 34])]);
    }

    #[tokio::test]
    async fn strict_mode_never_falls_back() {
        let dns = DnsServer::start([]).await;
        let strict = dns.resolver(DohMode::Strict);
        assert!(matches!(strict.resolve("missing.test").await, Err(ResolveError::NotFound(_))));
        dns.stop();
        let config = DohConfig::new(DohMode::Strict, "https://localhost:1/dns-query").unwrap();
        strict.configure(config);
        assert!(matches!(strict.resolve("other.test").await, Err(ResolveError::Doh { .. })));
    }

    #[tokio::test]
    async fn an_endpoint_with_an_untrusted_certificate_is_not_believed() {
        let dns = DnsServer::start([("site.test", "93.184.216.34")]).await;
        let tls = crate::tls_config([]).unwrap();
        let resolver = Resolver::new(dns.config(DohMode::Strict), tls);
        assert!(matches!(resolver.resolve("site.test").await, Err(ResolveError::Doh { .. })));
        assert_eq!(dns.queries(), 0);
    }
}
